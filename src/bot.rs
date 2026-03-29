use std::collections::BTreeMap;

use kuh_handel_lib::animals::{Animal, AnimalSet};
use kuh_handel_lib::messages::actions::*;
use kuh_handel_lib::messages::game_updates::*;
use kuh_handel_lib::player::base_player::PlayerId;
use kuh_handel_lib::player::player_actions::PlayerActions;
use kuh_handel_lib::player::wallet::Wallet;
use kuh_handel_lib::{Money, Value};

/// Tracks what we know about an opponent.
#[derive(Debug, Clone)]
struct OpponentInfo {
    animals: BTreeMap<Animal, usize>,
    money_min: Value,
    money_max: Value,
}

impl OpponentInfo {
    fn new(initial_money: Value) -> Self {
        OpponentInfo {
            animals: BTreeMap::new(),
            money_min: initial_money,
            money_max: initial_money,
        }
    }

    fn add_money(&mut self, amount: Value) {
        self.money_min += amount;
        self.money_max += amount;
    }

    fn sub_money(&mut self, amount: Value) {
        self.money_min = self.money_min.saturating_sub(amount);
        self.money_max = self.money_max.saturating_sub(amount);
    }

    fn add_animal(&mut self, animal: &Animal, count: usize) {
        *self.animals.entry(*animal).or_insert(0) += count;
    }

    fn remove_animal(&mut self, animal: &Animal, count: usize) {
        if let Some(c) = self.animals.get_mut(animal) {
            *c = c.saturating_sub(count);
            if *c == 0 {
                self.animals.remove(animal);
            }
        }
    }

    fn set_exact_money(&mut self, amount: Value) {
        self.money_min = amount;
        self.money_max = amount;
    }
}

pub struct NivBot {
    id: PlayerId,
    wallet: Wallet,
    owned_animals: BTreeMap<Animal, usize>,
    /// Animal value -> number of cards that exist for that animal type
    animal_occurrences: BTreeMap<Animal, usize>,
    opponents: BTreeMap<PlayerId, OpponentInfo>,
    turn_order: Vec<PlayerId>,
}

impl NivBot {
    pub fn new(id: String) -> Self {
        NivBot {
            id,
            wallet: Wallet::default(),
            owned_animals: BTreeMap::new(),
            animal_occurrences: BTreeMap::new(),
            opponents: BTreeMap::new(),
            turn_order: Vec::new(),
        }
    }

    // ── Scoring helpers ──

    /// Strategic value of gaining `count` more of this animal.
    /// Heavily rewards getting closer to a complete set.
    fn gain_value(&self, animal: &Animal, count: usize) -> f64 {
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1) as f64;
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0) as f64;
        let new_owned = (owned + count as f64).min(total);

        let frac_before = owned / total;
        let frac_after = new_owned / total;

        // Exponential reward for getting closer to completion
        let value = animal.value() as f64;
        let score_after = frac_after.powi(3) * value;
        let score_before = frac_before.powi(3) * value;

        // Massive bonus for actually completing the set
        if new_owned == total && owned < total {
            return value * 2.0 + (score_after - score_before);
        }

        score_after - score_before
    }

    /// Strategic cost of an opponent gaining `count` of this animal.
    fn opponent_gain_threat(&self, opponent: &PlayerId, animal: &Animal, count: usize) -> f64 {
        if let Some(info) = self.opponents.get(opponent) {
            let total = self.animal_occurrences.get(animal).copied().unwrap_or(1) as f64;
            let opp_owned = info.animals.get(animal).copied().unwrap_or(0) as f64;
            let new_owned = (opp_owned + count as f64).min(total);

            let value = animal.value() as f64;

            // High threat if opponent would complete a set
            if new_owned == total {
                return value * 3.0;
            }

            let frac_after = new_owned / total;
            frac_after.powi(2) * value
        } else {
            0.0
        }
    }

    /// What the animal is worth to me for bidding purposes (in money terms).
    fn bidding_value(&self, animal: &Animal) -> Value {
        let gain = self.gain_value(animal, 1);

        // Also consider defensive value: block the auction host from keeping it
        let max_threat: f64 = self
            .opponents
            .keys()
            .map(|opp| self.opponent_gain_threat(opp, animal, 1))
            .fold(0.0, f64::max);

        let combined = gain + max_threat * 0.3;
        combined as Value
    }

    // ── Money helpers ──

    /// Get the best bill combination to pay at least `amount`.
    /// Returns empty vec if we can't afford it.
    fn get_bills_for(&self, amount: Value) -> Vec<Money> {
        if amount == 0 {
            return vec![];
        }
        let combos = self.wallet.propose_bill_combinations(amount, false);
        match combos.first() {
            Some((_, bills)) => bills.clone(),
            None => vec![],
        }
    }

    /// Can we actually pay this amount?
    fn can_pay(&self, amount: Value) -> bool {
        if amount == 0 {
            return true;
        }
        !self
            .wallet
            .propose_bill_combinations(amount, false)
            .is_empty()
    }

    /// Get the highest bid from an auction round.
    fn highest_bid(bids: &[(PlayerId, Bidding)]) -> Option<(&PlayerId, Value)> {
        bids.iter()
            .filter_map(|(id, b)| match b {
                Bidding::Bid(v) => Some((id, *v)),
                Bidding::Pass() => None,
            })
            .max_by_key(|(_, v)| *v)
    }

    // ── Trade helpers ──

    /// Find the best trade we can make.
    /// Returns (opponent, animal, count, money_to_offer).
    fn find_best_trade(&self) -> Option<InitialTrade> {
        let mut best: Option<(f64, InitialTrade)> = None;

        for (opp_id, opp_info) in &self.opponents {
            for (animal, &my_count) in &self.owned_animals {
                let opp_count = opp_info.animals.get(animal).copied().unwrap_or(0);
                if opp_count == 0 {
                    continue;
                }

                let total = self.animal_occurrences.get(animal).copied().unwrap_or(0);
                // We can only trade if we don't already have all of them
                if my_count >= total {
                    continue;
                }

                let trade_count = my_count.min(opp_count);

                // Value to us of gaining these animals
                let my_gain = self.gain_value(animal, trade_count);

                // To win the trade, offer enough to outbid opponent.
                // Offer up to what we think is worth it.
                let max_offer = (my_gain * 0.5) as Value;
                let offer_amount = max_offer.min(self.wallet.total_money());
                let bills = self.get_bills_for(offer_amount);

                // Only trade if it has positive value for us
                if my_gain > 0.0 {
                    let score = my_gain;
                    if best.as_ref().map_or(true, |(s, _)| score > *s) {
                        best = Some((
                            score,
                            InitialTrade {
                                opponent: opp_id.clone(),
                                animal: *animal,
                                animal_count: trade_count,
                                amount: bills,
                            },
                        ));
                    }
                }
            }
        }

        best.map(|(_, trade)| trade)
    }

    /// Check if a trade is valid (we own the animal and opponent exists).
    fn validate_trade(&self, trade: &InitialTrade) -> bool {
        let my_count = self.owned_animals.get(&trade.animal).copied().unwrap_or(0);
        if my_count < trade.animal_count {
            return false;
        }
        if trade.animal_count == 0 {
            return false;
        }
        if !self.opponents.contains_key(&trade.opponent) {
            return false;
        }
        // Verify we can actually pay the offered amount
        self.wallet.check_if_exact(&trade.amount)
    }

    // ── Update handlers ──

    fn handle_auction_update(&mut self, auction_kind: AuctionKind) {
        match auction_kind {
            AuctionKind::NoBiddings { host_id, animal } => {
                if host_id == self.id {
                    *self.owned_animals.entry(animal).or_insert(0) += 1;
                } else if let Some(info) = self.opponents.get_mut(&host_id) {
                    info.add_animal(&animal, 1);
                }
            }
            AuctionKind::NormalAuction {
                rounds,
                from,
                to,
                money_transfer,
            } => {
                let animal = *rounds.animal;
                match money_transfer {
                    MoneyTransfer::Private { amount } => {
                        let total: Value = amount.iter().sum();
                        if from == self.id {
                            // We bought: pay money, gain animal
                            let _ = self.wallet.withdraw(&amount);
                            *self.owned_animals.entry(animal).or_insert(0) += 1;
                            if let Some(info) = self.opponents.get_mut(&to) {
                                info.add_money(total);
                            }
                        } else if to == self.id {
                            // We sold: receive money, lose nothing (we were host, animal goes to buyer)
                            self.wallet.deposit(&amount);
                            if let Some(info) = self.opponents.get_mut(&from) {
                                info.add_animal(&animal, 1);
                                info.sub_money(total);
                            }
                        }
                    }
                    MoneyTransfer::Public {
                        card_amount: _,
                        min_value,
                    } => {
                        // We're not directly involved
                        if let Some(info) = self.opponents.get_mut(&from) {
                            info.add_animal(&animal, 1);
                            info.sub_money(min_value);
                        }
                        if let Some(info) = self.opponents.get_mut(&to) {
                            info.add_money(min_value);
                        }
                    }
                }
            }
        }
    }

    fn handle_trade_update(
        &mut self,
        challenger: PlayerId,
        opponent: PlayerId,
        animal: Animal,
        animal_count: usize,
        receiver: PlayerId,
        money_trade: MoneyTrade,
    ) {
        let loser = if receiver == challenger {
            opponent.clone()
        } else {
            challenger.clone()
        };

        match money_trade {
            MoneyTrade::Private {
                challenger_card_offer,
                opponent_card_offer,
            } => {
                // We are one of the participants
                if self.id == receiver {
                    *self.owned_animals.entry(animal).or_insert(0) += animal_count;
                    if let Some(info) = self.opponents.get_mut(&loser) {
                        info.remove_animal(&animal, animal_count);
                    }
                } else if self.id == loser {
                    // We lost animals
                    if let Some(c) = self.owned_animals.get_mut(&animal) {
                        *c = c.saturating_sub(animal_count);
                        if *c == 0 {
                            self.owned_animals.remove(&animal);
                        }
                    }
                    if let Some(info) = self.opponents.get_mut(&receiver) {
                        info.add_animal(&animal, animal_count);
                    }
                }

                // Handle money: challenger always sends their offer, opponent may counter
                if self.id == challenger {
                    let _ = self.wallet.withdraw(&challenger_card_offer);
                    if let Some(opp_offer) = opponent_card_offer {
                        self.wallet.deposit(&opp_offer);
                    }
                } else if self.id == opponent {
                    self.wallet.deposit(&challenger_card_offer);
                    if let Some(opp_offer) = opponent_card_offer {
                        let _ = self.wallet.withdraw(&opp_offer);
                    }
                }
            }
            MoneyTrade::Public {
                challenger_card_offer: _,
                opponent_card_offer: _,
            } => {
                // Not involved, just track animals
                if let Some(info) = self.opponents.get_mut(&receiver) {
                    info.add_animal(&animal, animal_count);
                }
                if let Some(info) = self.opponents.get_mut(&loser) {
                    info.remove_animal(&animal, animal_count);
                }
            }
        }
    }

    fn handle_start(
        &mut self,
        wallet: Wallet,
        players_in_turn_order: Vec<PlayerId>,
        animals: Vec<AnimalSet>,
    ) {
        let initial_money = wallet.total_money();
        self.wallet = wallet;
        self.owned_animals.clear();
        self.animal_occurrences.clear();
        self.opponents.clear();
        self.turn_order = players_in_turn_order.clone();

        for set in &animals {
            self.animal_occurrences
                .insert(*set.animal(), set.occurrences());
        }

        for player in &players_in_turn_order {
            if *player != self.id {
                self.opponents
                    .insert(player.clone(), OpponentInfo::new(initial_money));
            }
        }
    }

    fn handle_expose(&mut self, player: PlayerId, wallet: Wallet) {
        if let Some(info) = self.opponents.get_mut(&player) {
            info.set_exact_money(wallet.total_money());
        }
    }

    fn handle_inflation(&mut self, money: Money) {
        self.wallet.add_money(money);
        for info in self.opponents.values_mut() {
            info.add_money(money);
        }
    }
}

impl PlayerActions for NivBot {
    fn _draw_or_trade(&mut self) -> PlayerTurnDecision {
        // Try to find a good trade first
        if let Some(trade) = self.find_best_trade() {
            if self.validate_trade(&trade) {
                // Only trade if we're gaining significant value
                let gain = self.gain_value(&trade.animal, trade.animal_count);
                if gain > trade.animal.value() as f64 * 0.3 {
                    return PlayerTurnDecision::Trade(trade);
                }
            }
        }

        PlayerTurnDecision::Draw()
    }

    fn _trade(&mut self) -> InitialTrade {
        // This is called when server forces us to trade (after we chose Trade in draw_or_trade)
        // Should return same trade as what we decided in draw_or_trade
        if let Some(trade) = self.find_best_trade() {
            if self.validate_trade(&trade) {
                return trade;
            }
        }

        // Fallback: find ANY valid trade to avoid illegal move
        for (opp_id, opp_info) in &self.opponents {
            for (animal, &my_count) in &self.owned_animals {
                let opp_count = opp_info.animals.get(animal).copied().unwrap_or(0);
                if opp_count > 0 && my_count > 0 {
                    let trade_count = my_count.min(opp_count);
                    return InitialTrade {
                        opponent: opp_id.clone(),
                        animal: *animal,
                        animal_count: trade_count,
                        amount: vec![],
                    };
                }
            }
        }

        // Should never reach here if we checked in draw_or_trade properly.
        // Return a minimal fallback using first opponent and first animal.
        let opp_id = self
            .opponents
            .keys()
            .next()
            .cloned()
            .unwrap_or_default();
        let animal = self
            .owned_animals
            .keys()
            .next()
            .copied()
            .unwrap_or_else(|| Animal::new(0));
        InitialTrade {
            opponent: opp_id,
            animal,
            animal_count: 1,
            amount: vec![],
        }
    }

    fn _provide_bidding(&mut self, state: AuctionRound) -> Bidding {
        let animal = &*state.animal;
        let my_value = self.bidding_value(animal);

        let current_highest = Self::highest_bid(&state.bids);

        // Don't bid against ourselves
        if let Some((bidder, _)) = current_highest {
            if *bidder == self.id {
                return Bidding::Pass();
            }
        }

        let current_price = current_highest.map(|(_, v)| v).unwrap_or(0);

        // Bid 10 above current, rounded up to next 10
        let my_bid = (current_price / 10) * 10 + 10;

        // Only bid if we can afford it AND the value justifies it
        if my_bid <= my_value && self.can_pay(my_bid) {
            Bidding::Bid(my_bid)
        } else {
            Bidding::Pass()
        }
    }

    fn _buy_or_sell(&mut self, state: AuctionRound) -> AuctionDecision {
        let animal = &*state.animal;
        let highest = Self::highest_bid(&state.bids);
        let price = highest.map(|(_, v)| v).unwrap_or(0);

        let my_value = self.bidding_value(animal);

        // Buy if we value the animal more than the price and can pay
        if my_value > price && self.can_pay(price) {
            AuctionDecision::Buy()
        } else {
            AuctionDecision::Sell()
        }
    }

    fn _send_money_to_player(&mut self, _player: &PlayerId, amount: Value) -> SendMoney {
        if amount == 0 {
            return SendMoney::Amount(vec![]);
        }

        let bills = self.get_bills_for(amount);
        if bills.is_empty() {
            // We truly cannot pay — must admit bluff
            SendMoney::WasBluff()
        } else {
            SendMoney::Amount(bills)
        }
    }

    fn _respond_to_trade(&mut self, offer: TradeOffer) -> TradeOpponentDecision {
        let animal = &offer.animal;
        let count = offer.animal_count;

        // How much do we value keeping these animals?
        let my_loss = self.gain_value(animal, count);

        // How much does the challenger gain?
        let challenger_gain = self.opponent_gain_threat(&offer.challenger, animal, count);

        // If the challenger is close to completing a set, we should counter-offer aggressively
        // to try to keep our cards (by outbidding them)
        if challenger_gain > my_loss * 1.5 || my_loss > animal.value() as f64 * 0.5 {
            // Counter-offer: try to keep our animals by offering more money
            let offer_value = (my_loss * 0.8) as Value;
            let max_offer = offer_value.min(self.wallet.total_money());
            if max_offer > 0 {
                let bills = self.get_bills_for(max_offer);
                if !bills.is_empty() && self.wallet.check_if_exact(&bills) {
                    return TradeOpponentDecision::CounterOffer(bills);
                }
            }
        }

        // If the trade doesn't matter much, accept (save our money)
        TradeOpponentDecision::Accept()
    }

    fn _receive_game_update(&mut self, update: GameUpdate) -> NoAction {
        match update {
            GameUpdate::Auction(auction_kind) => self.handle_auction_update(auction_kind),
            GameUpdate::Trade {
                challenger,
                opponent,
                animal,
                animal_count,
                receiver,
                money_trade,
            } => self.handle_trade_update(
                challenger,
                opponent,
                animal,
                animal_count,
                receiver,
                money_trade,
            ),
            GameUpdate::Start {
                wallet,
                players_in_turn_order,
                animals,
            } => self.handle_start(wallet, players_in_turn_order, animals),
            GameUpdate::End {
                ranking,
                illegal_moves_made,
            } => {
                println!("Game ended! Ranking: {:?}", ranking);
                if !illegal_moves_made.is_empty() {
                    println!("Illegal moves: {:?}", illegal_moves_made);
                }
            }
            GameUpdate::ExposePlayer { player, wallet } => self.handle_expose(player, wallet),
            GameUpdate::Inflation(money) => self.handle_inflation(money),
        }

        NoAction::Ok()
    }
}
