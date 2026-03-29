use std::collections::BTreeMap;

use kuh_handel_lib::animals::{Animal, AnimalSet};
use kuh_handel_lib::messages::actions::*;
use kuh_handel_lib::messages::game_updates::*;
use kuh_handel_lib::player::base_player::PlayerId;
use kuh_handel_lib::player::player_actions::PlayerActions;
use kuh_handel_lib::player::wallet::Wallet;
use kuh_handel_lib::{Money, Value};

// ── Opponent Profiling ──

#[derive(Debug, Clone)]
struct OpponentProfile {
    animals: BTreeMap<Animal, usize>,
    money_min: Value,
    money_max: Value,
    // Behavioral tracking
    total_bids_placed: usize,
    total_bid_value: Value,
    auctions_participated: usize,
    trades_won: usize,
    trades_lost: usize,
    times_exposed: usize,
    /// Estimated risk parameter (0.0 - 1.0), derived from bidding behavior
    estimated_risk: f32,
    /// How many complete sets this opponent has
    complete_sets: usize,
}

impl OpponentProfile {
    fn new(initial_money: Value) -> Self {
        OpponentProfile {
            animals: BTreeMap::new(),
            money_min: initial_money,
            money_max: initial_money,
            total_bids_placed: 0,
            total_bid_value: 0,
            auctions_participated: 0,
            trades_won: 0,
            trades_lost: 0,
            times_exposed: 0,
            estimated_risk: 0.5, // assume moderate until we learn more
            complete_sets: 0,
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

    fn est_money(&self) -> Value {
        (self.money_min + self.money_max) / 2
    }

    /// Update risk estimate based on observed bid relative to wallet
    fn observe_bid(&mut self, bid_value: Value) {
        self.total_bids_placed += 1;
        self.total_bid_value += bid_value;
        self.auctions_participated += 1;

        // Estimate risk as ratio of avg bid to estimated wallet
        let est_wallet = self.est_money().max(1);
        let avg_bid = self.total_bid_value / self.total_bids_placed.max(1);
        self.estimated_risk = (avg_bid as f32 / est_wallet as f32).min(1.0);
    }

    fn update_complete_sets(&mut self, animal_occurrences: &BTreeMap<Animal, usize>) {
        self.complete_sets = 0;
        for (animal, &count) in &self.animals {
            let total = animal_occurrences.get(animal).copied().unwrap_or(0);
            if total > 0 && count >= total {
                self.complete_sets += 1;
            }
        }
    }
}

// ── Main Bot ──

pub struct NivBot {
    id: PlayerId,
    wallet: Wallet,
    owned_animals: BTreeMap<Animal, usize>,
    animal_occurrences: BTreeMap<Animal, usize>,
    opponents: BTreeMap<PlayerId, OpponentProfile>,
    num_players: usize,
    total_animal_value: Value,
    /// How many cards have been drawn (game progress indicator)
    cards_drawn: usize,
    total_cards: usize,
    /// Our complete sets count
    our_complete_sets: usize,
}

impl NivBot {
    pub fn new(id: String) -> Self {
        NivBot {
            id,
            wallet: Wallet::default(),
            owned_animals: BTreeMap::new(),
            animal_occurrences: BTreeMap::new(),
            opponents: BTreeMap::new(),
            num_players: 1,
            total_animal_value: 0,
            cards_drawn: 0,
            total_cards: 0,
            our_complete_sets: 0,
        }
    }

    // ── Game Progress ──

    /// 0.0 = start, 1.0 = end
    fn game_progress(&self) -> f64 {
        if self.total_cards == 0 {
            return 0.0;
        }
        self.cards_drawn as f64 / self.total_cards as f64
    }

    fn update_our_sets(&mut self) {
        self.our_complete_sets = 0;
        for (animal, &count) in &self.owned_animals {
            let total = self.animal_occurrences.get(animal).copied().unwrap_or(0);
            if total > 0 && count >= total {
                self.our_complete_sets += 1;
            }
        }
    }

    // ── Scoring ──

    /// Dynamic completion multiplier based on how many of this animal we own.
    fn completion_multiplier(&self, animal: &Animal, extra: usize) -> f64 {
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0) + extra;

        if owned >= total {
            return 10.0; // completing a set is extremely valuable
        }

        match (owned, total) {
            (0, _) => 0.1,
            (o, t) if o == t - 1 => 5.0,  // one away from complete
            (o, t) if o == t - 2 => 1.5,  // two away
            (o, t) => (o as f64 / t as f64).powi(2) * 2.0,
        }
    }

    /// How valuable is gaining `count` more of this animal to us?
    fn gain_value(&self, animal: &Animal, count: usize) -> f64 {
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let new_owned = (owned + count).min(total);
        let value = animal.value() as f64;

        // Set completion bonus: this is what wins games
        if new_owned >= total && owned < total {
            // Factor in how many sets we already have (multiplier effect)
            let sets_after = self.our_complete_sets + 1;
            return value * sets_after as f64 * 2.0;
        }

        // Progressive value based on how close to completion
        let mult_before = self.completion_multiplier(animal, 0);
        let mult_after = self.completion_multiplier(animal, count);
        (mult_after - mult_before) * value
    }

    /// How costly is losing `count` of this animal?
    fn loss_value(&self, animal: &Animal, count: usize) -> f64 {
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let value = animal.value() as f64;

        if owned == 0 {
            return 0.0;
        }

        // Losing a complete set is devastating
        if owned >= total && owned.saturating_sub(count) < total {
            return value * (self.our_complete_sets as f64) * 3.0;
        }

        let new_owned = owned.saturating_sub(count);
        let mult_before = self.completion_multiplier(animal, 0);
        // Temporarily compute multiplier for reduced count
        let mult_after = {
            let total_f = total as f64;
            let new_f = new_owned as f64;
            if new_owned == 0 {
                0.1
            } else if new_owned == total - 1 {
                5.0
            } else {
                (new_f / total_f).powi(2) * 2.0
            }
        };
        (mult_before - mult_after).max(0.0) * value
    }

    /// How threatening is it if this opponent gains `count` of this animal?
    fn opponent_threat(&self, opp_id: &PlayerId, animal: &Animal, count: usize) -> f64 {
        let Some(info) = self.opponents.get(opp_id) else {
            return 0.0;
        };
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let opp_owned = info.animals.get(animal).copied().unwrap_or(0);
        let new_owned = (opp_owned + count).min(total);
        let value = animal.value() as f64;

        // Opponent completing a set is bad for us
        if new_owned >= total {
            return value * (info.complete_sets as f64 + 1.0) * 2.0;
        }

        // Getting close is still concerning
        if new_owned == total - 1 {
            return value * 1.5;
        }

        let frac = new_owned as f64 / total as f64;
        frac.powi(2) * value
    }

    /// How much we'd pay for this animal in an auction.
    fn auction_value(&self, animal: &Animal, host: &PlayerId) -> Value {
        let my_gain = self.gain_value(animal, 1);
        let host_threat = self.opponent_threat(host, animal, 1);

        // Consider all opponents' threats
        let max_threat: f64 = self
            .opponents
            .keys()
            .map(|opp| self.opponent_threat(opp, animal, 1))
            .fold(0.0, f64::max);

        // Dynamic budget: spend more as game progresses
        let progress = self.game_progress();
        let budget_fraction = 0.4 + progress * 0.4; // 40% early → 80% late
        let spending_limit = (self.wallet.total_money() as f64 * budget_fraction) as Value;

        let raw_value = (my_gain + host_threat * 0.5 + max_threat * 0.3) as Value;
        raw_value.min(spending_limit)
    }

    // ── Money helpers ──

    fn get_bills_for(&self, amount: Value) -> Vec<Money> {
        if amount == 0 {
            return vec![];
        }
        let combos = self.wallet.propose_bill_combinations(amount, false);
        combos.first().map(|(_, bills)| bills.clone()).unwrap_or_default()
    }

    fn can_pay(&self, amount: Value) -> bool {
        amount == 0 || !self.wallet.propose_bill_combinations(amount, false).is_empty()
    }

    fn highest_bid(bids: &[(PlayerId, Bidding)]) -> Option<(&PlayerId, Value)> {
        bids.iter()
            .filter_map(|(id, b)| match b {
                Bidding::Bid(v) => Some((id, *v)),
                Bidding::Pass() => None,
            })
            .max_by_key(|(_, v)| *v)
    }

    // ── Trade helpers ──

    /// Can we legally initiate a trade for this animal with this opponent?
    fn can_trade_with(&self, opp_id: &PlayerId, animal: &Animal) -> Option<usize> {
        let my_count = self.owned_animals.get(animal).copied().unwrap_or(0);
        if my_count == 0 {
            return None;
        }
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(0);
        if my_count >= total {
            return None;
        }
        let opp_count = self
            .opponents
            .get(opp_id)
            .and_then(|info| info.animals.get(animal).copied())
            .unwrap_or(0);
        if opp_count == 0 {
            return None;
        }
        Some(my_count.min(opp_count))
    }

    /// Find the best LEGAL trade. Strategy: maximize our gain, minimize spend.
    fn find_best_trade(&self) -> Option<InitialTrade> {
        let mut best: Option<(f64, InitialTrade)> = None;

        for (opp_id, opp_info) in &self.opponents {
            for animal in self.animal_occurrences.keys() {
                let Some(trade_count) = self.can_trade_with(opp_id, animal) else {
                    continue;
                };

                let my_gain = self.gain_value(animal, trade_count);
                if my_gain <= 0.0 {
                    continue;
                }

                // Smart money offer: based on opponent's estimated risk and wealth
                // Low-risk opponents are easier to outbid
                let opp_spending_power =
                    (opp_info.est_money() as f64 * opp_info.estimated_risk as f64) as Value;
                // Offer just above what we think they'll counter with
                let offer_amount = (opp_spending_power + 10).min(self.wallet.total_money());
                let bills = self.get_bills_for(offer_amount);

                // Score: prioritize high-gain trades, penalize expensive ones
                let cost_penalty = offer_amount as f64 / self.wallet.total_money().max(1) as f64;
                let score = my_gain * (1.0 + 0.5 * (1.0 - cost_penalty));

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

        best.map(|(_, trade)| trade)
    }

    /// Find ANY legal trade (fallback).
    fn find_any_valid_trade(&self) -> Option<InitialTrade> {
        for (opp_id, _) in &self.opponents {
            for animal in self.animal_occurrences.keys() {
                if let Some(trade_count) = self.can_trade_with(opp_id, animal) {
                    return Some(InitialTrade {
                        opponent: opp_id.clone(),
                        animal: *animal,
                        animal_count: trade_count,
                        amount: vec![],
                    });
                }
            }
        }
        None
    }

    // ── Update handlers ──

    fn handle_auction_update(&mut self, auction_kind: AuctionKind) {
        self.cards_drawn += 1;

        match auction_kind {
            AuctionKind::NoBiddings { host_id, animal } => {
                if host_id == self.id {
                    *self.owned_animals.entry(animal).or_insert(0) += 1;
                } else if let Some(info) = self.opponents.get_mut(&host_id) {
                    info.add_animal(&animal, 1);
                    info.update_complete_sets(&self.animal_occurrences);
                }
            }
            AuctionKind::NormalAuction {
                rounds,
                from,
                to,
                money_transfer,
            } => {
                let animal = *rounds.animal;

                // Track bidding behavior for ALL participants
                for (player_id, bid) in &rounds.bids {
                    if *player_id != self.id {
                        if let Bidding::Bid(value) = bid {
                            if let Some(info) = self.opponents.get_mut(player_id) {
                                info.observe_bid(*value);
                            }
                        }
                    }
                }

                match money_transfer {
                    MoneyTransfer::Private { amount } => {
                        let total: Value = amount.iter().sum();
                        if from == self.id {
                            let _ = self.wallet.withdraw(&amount);
                            *self.owned_animals.entry(animal).or_insert(0) += 1;
                            if let Some(info) = self.opponents.get_mut(&to) {
                                info.add_money(total);
                            }
                        } else if to == self.id {
                            self.wallet.deposit(&amount);
                            if let Some(info) = self.opponents.get_mut(&from) {
                                info.add_animal(&animal, 1);
                                info.sub_money(total);
                                info.update_complete_sets(&self.animal_occurrences);
                            }
                        }
                    }
                    MoneyTransfer::Public {
                        card_amount: _,
                        min_value,
                    } => {
                        if let Some(info) = self.opponents.get_mut(&from) {
                            info.add_animal(&animal, 1);
                            info.sub_money(min_value);
                            info.update_complete_sets(&self.animal_occurrences);
                        }
                        if let Some(info) = self.opponents.get_mut(&to) {
                            info.add_money(min_value);
                        }
                    }
                }
            }
        }
        self.update_our_sets();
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

        // Track trade behavior
        if let Some(info) = self.opponents.get_mut(&receiver) {
            info.trades_won += 1;
        }
        if let Some(info) = self.opponents.get_mut(&loser) {
            info.trades_lost += 1;
        }

        match money_trade {
            MoneyTrade::Private {
                challenger_card_offer,
                opponent_card_offer,
            } => {
                if self.id == receiver {
                    *self.owned_animals.entry(animal).or_insert(0) += animal_count;
                    if let Some(info) = self.opponents.get_mut(&loser) {
                        info.remove_animal(&animal, animal_count);
                        info.update_complete_sets(&self.animal_occurrences);
                    }
                } else if self.id == loser {
                    if let Some(c) = self.owned_animals.get_mut(&animal) {
                        *c = c.saturating_sub(animal_count);
                        if *c == 0 {
                            self.owned_animals.remove(&animal);
                        }
                    }
                    if let Some(info) = self.opponents.get_mut(&receiver) {
                        info.add_animal(&animal, animal_count);
                        info.update_complete_sets(&self.animal_occurrences);
                    }
                } else {
                    // We're observing others trade
                    if let Some(info) = self.opponents.get_mut(&receiver) {
                        info.add_animal(&animal, animal_count);
                        info.update_complete_sets(&self.animal_occurrences);
                    }
                    if let Some(info) = self.opponents.get_mut(&loser) {
                        info.remove_animal(&animal, animal_count);
                        info.update_complete_sets(&self.animal_occurrences);
                    }
                }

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
                if let Some(info) = self.opponents.get_mut(&receiver) {
                    info.add_animal(&animal, animal_count);
                    info.update_complete_sets(&self.animal_occurrences);
                }
                if let Some(info) = self.opponents.get_mut(&loser) {
                    info.remove_animal(&animal, animal_count);
                    info.update_complete_sets(&self.animal_occurrences);
                }
            }
        }
        self.update_our_sets();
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
        self.num_players = players_in_turn_order.len();
        self.total_animal_value = 0;
        self.cards_drawn = 0;
        self.total_cards = 0;
        self.our_complete_sets = 0;

        for set in &animals {
            self.animal_occurrences
                .insert(*set.animal(), set.occurrences());
            self.total_animal_value += set.animal().value();
            self.total_cards += set.occurrences();
        }

        for player in &players_in_turn_order {
            if *player != self.id {
                self.opponents
                    .insert(player.clone(), OpponentProfile::new(initial_money));
            }
        }
    }

    fn handle_expose(&mut self, player: PlayerId, wallet: Wallet) {
        if let Some(info) = self.opponents.get_mut(&player) {
            info.set_exact_money(wallet.total_money());
            info.times_exposed += 1;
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
        if let Some(trade) = self.find_best_trade() {
            let gain = self.gain_value(&trade.animal, trade.animal_count);
            // Trade if the gain is worthwhile — lower threshold to trade more aggressively
            if gain > 0.5 {
                return PlayerTurnDecision::Trade(trade);
            }
        }
        PlayerTurnDecision::Draw()
    }

    fn _trade(&mut self) -> InitialTrade {
        if let Some(trade) = self.find_best_trade() {
            return trade;
        }
        if let Some(trade) = self.find_any_valid_trade() {
            return trade;
        }
        // Last resort
        let opp_id = self.opponents.keys().next().cloned().unwrap_or_default();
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

        // Don't bid against ourselves
        if let Some((bidder, _)) = Self::highest_bid(&state.bids) {
            if *bidder == self.id {
                return Bidding::Pass();
            }
        }

        let current_price = Self::highest_bid(&state.bids).map(|(_, v)| v).unwrap_or(0);
        let my_bid = (current_price / 10) * 10 + 10;

        // Calculate how much this animal is worth to us
        let max_willing = self.auction_value(animal, &state.host);

        // Special case: if we have 3/4, go aggressive (up to 80% wallet)
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let max_willing = if owned + 1 >= total && owned > 0 {
            // One card from completing! Go all-in (almost)
            (self.wallet.total_money() as f64 * 0.85) as Value
        } else {
            max_willing
        };

        // Also bid defensively: if any opponent is one card from completing
        let defensive_bid = self
            .opponents
            .iter()
            .any(|(_, info)| {
                let opp_owned = info.animals.get(animal).copied().unwrap_or(0);
                opp_owned + 1 >= total && opp_owned > 0
            });

        let max_willing = if defensive_bid && max_willing < my_bid {
            // Bump up our willingness to block
            (self.wallet.total_money() as f64 * 0.5) as Value
        } else {
            max_willing
        };

        if my_bid > 0 && my_bid <= max_willing && self.can_pay(my_bid) {
            Bidding::Bid(my_bid)
        } else {
            Bidding::Pass()
        }
    }

    fn _buy_or_sell(&mut self, state: AuctionRound) -> AuctionDecision {
        let animal = &*state.animal;
        let price = Self::highest_bid(&state.bids).map(|(_, v)| v).unwrap_or(0);

        let my_gain = self.gain_value(animal, 1);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);

        // Always buy if it completes a set and we can afford it
        if owned + 1 >= total && owned > 0 && self.can_pay(price) {
            return AuctionDecision::Buy();
        }

        // Buy if the value justifies the price
        if (my_gain as Value) > price && self.can_pay(price) {
            return AuctionDecision::Buy();
        }

        // Consider: would selling help an opponent complete a set?
        if let Some((buyer_id, _)) = Self::highest_bid(&state.bids) {
            let threat = self.opponent_threat(buyer_id, animal, 1);
            if threat > animal.value() as f64 * 2.0 && self.can_pay(price) {
                // Better to buy it ourselves than let opponent complete a set
                return AuctionDecision::Buy();
            }
        }

        // Sell: we get money, which is also useful
        AuctionDecision::Sell()
    }

    fn _send_money_to_player(&mut self, _player: &PlayerId, amount: Value) -> SendMoney {
        if amount == 0 {
            return SendMoney::Amount(vec![]);
        }
        let bills = self.get_bills_for(amount);
        if bills.is_empty() {
            SendMoney::WasBluff()
        } else {
            SendMoney::Amount(bills)
        }
    }

    fn _respond_to_trade(&mut self, offer: TradeOffer) -> TradeOpponentDecision {
        let animal = &offer.animal;
        let count = offer.animal_count;

        let my_loss = self.loss_value(animal, count);
        let challenger_threat = self.opponent_threat(&offer.challenger, animal, count);

        // How many cards do we have and need?
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);

        // ALWAYS counter-offer if losing would break our near-complete set
        if owned >= total - 1 && owned > 0 {
            let budget = (self.wallet.total_money() as f64 * 0.8) as Value;
            if budget > 0 {
                let bills = self.get_bills_for(budget);
                if !bills.is_empty() && self.wallet.check_if_exact(&bills) {
                    return TradeOpponentDecision::CounterOffer(bills);
                }
            }
        }

        // Counter if challenger would complete a set
        let challenger_owned = self
            .opponents
            .get(&offer.challenger)
            .and_then(|info| info.animals.get(animal).copied())
            .unwrap_or(0);
        if challenger_owned + count >= total && challenger_owned > 0 {
            let budget = (self.wallet.total_money() as f64 * 0.7) as Value;
            if budget > 0 {
                let bills = self.get_bills_for(budget);
                if !bills.is_empty() && self.wallet.check_if_exact(&bills) {
                    return TradeOpponentDecision::CounterOffer(bills);
                }
            }
        }

        // Counter if the trade is significantly bad for us
        if my_loss > animal.value() as f64 * 0.5 || challenger_threat > animal.value() as f64 {
            let budget =
                (my_loss.max(challenger_threat) * 0.5) as Value;
            let budget = budget.min(self.wallet.total_money() / 2);
            if budget > 0 {
                let bills = self.get_bills_for(budget);
                if !bills.is_empty() && self.wallet.check_if_exact(&bills) {
                    return TradeOpponentDecision::CounterOffer(bills);
                }
            }
        }

        // Otherwise accept — save our money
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
                println!("Ranking: {:?}", ranking);
                if !illegal_moves_made.is_empty() {
                    println!("ILLEGAL MOVES: {:?}", illegal_moves_made);
                }
            }
            GameUpdate::ExposePlayer { player, wallet } => self.handle_expose(player, wallet),
            GameUpdate::Inflation(money) => self.handle_inflation(money),
        }
        NoAction::Ok()
    }
}
