use std::collections::BTreeMap;

use kuh_handel_lib::animals::{Animal, AnimalSet};
use kuh_handel_lib::messages::actions::*;
use kuh_handel_lib::messages::game_updates::*;
use kuh_handel_lib::player::base_player::PlayerId;
use kuh_handel_lib::player::player_actions::PlayerActions;
use kuh_handel_lib::player::wallet::Wallet;
use kuh_handel_lib::{Money, Value};

use crate::session::{KnownOpponent, SessionData};

// ── Per-game opponent tracking ──

#[derive(Debug, Clone)]
struct OpponentProfile {
    animals: BTreeMap<Animal, usize>,
    money_min: Value,
    money_max: Value,
    total_bids_placed: usize,
    total_bid_value: Value,
    auctions_participated: usize,
    trades_won: usize,
    trades_lost: usize,
    times_exposed: usize,
    estimated_risk: f32,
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
            estimated_risk: 0.5,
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

    fn observe_bid(&mut self, bid_value: Value) {
        self.total_bids_placed += 1;
        self.total_bid_value += bid_value;
        self.auctions_participated += 1;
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

    /// Convert to session-persistent KnownOpponent data
    fn to_known(&self) -> KnownOpponent {
        let total_trades = (self.trades_won + self.trades_lost).max(1);
        KnownOpponent {
            estimated_risk: self.estimated_risk,
            counter_offer_rate: self.trades_won as f32 / total_trades as f32,
            games_seen: 1,
            total_bids: self.total_bids_placed,
            total_bid_value: self.total_bid_value,
            trades_won: self.trades_won,
            trades_lost: self.trades_lost,
            times_exposed: self.times_exposed,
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
    cards_drawn: usize,
    pub game_mode: String,
    total_cards: usize,
    our_complete_sets: usize,
    pub session: SessionData,
    pub session_name: String,
}

impl NivBot {
    pub fn new(id: String, session: SessionData, game_mode: String, session_name: String) -> Self {
        NivBot {
            id,
            wallet: Wallet::default(),
            owned_animals: BTreeMap::new(),
            animal_occurrences: BTreeMap::new(),
            opponents: BTreeMap::new(),
            num_players: 1,
            total_animal_value: 0,
            cards_drawn: 0,
            game_mode,
            total_cards: 0,
            our_complete_sets: 0,
            session,
            session_name,
        }
    }

    // ── Game Progress ──

    fn game_progress(&self) -> f64 {
        if self.total_cards == 0 { 0.0 } else { self.cards_drawn as f64 / self.total_cards as f64 }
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

    fn completion_multiplier(&self, animal: &Animal, extra: usize) -> f64 {
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0) + extra;
        if owned >= total { return 10.0; }
        match (owned, total) {
            (0, _) => 0.1,
            (o, t) if o == t - 1 => 5.0,
            (o, t) if o == t - 2 => 1.5,
            (o, t) => (o as f64 / t as f64).powi(2) * 2.0,
        }
    }

    fn gain_value(&self, animal: &Animal, count: usize) -> f64 {
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let new_owned = (owned + count).min(total);
        let value = animal.value() as f64;
        if new_owned >= total && owned < total {
            let sets_after = self.our_complete_sets + 1;
            return value * sets_after as f64 * 2.0;
        }
        let mult_before = self.completion_multiplier(animal, 0);
        let mult_after = self.completion_multiplier(animal, count);
        (mult_after - mult_before) * value
    }

    fn loss_value(&self, animal: &Animal, count: usize) -> f64 {
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let value = animal.value() as f64;
        if owned == 0 { return 0.0; }
        if owned >= total && owned.saturating_sub(count) < total {
            return value * (self.our_complete_sets as f64) * 3.0;
        }
        let new_owned = owned.saturating_sub(count);
        let mult_before = self.completion_multiplier(animal, 0);
        let mult_after = if new_owned == 0 { 0.1 } else if new_owned == total - 1 { 5.0 } else { (new_owned as f64 / total as f64).powi(2) * 2.0 };
        (mult_before - mult_after).max(0.0) * value
    }

    fn opponent_threat(&self, opp_id: &PlayerId, animal: &Animal, count: usize) -> f64 {
        let Some(info) = self.opponents.get(opp_id) else { return 0.0; };
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);
        let opp_owned = info.animals.get(animal).copied().unwrap_or(0);
        let new_owned = (opp_owned + count).min(total);
        let value = animal.value() as f64;
        if new_owned >= total { return value * (info.complete_sets as f64 + 1.0) * 2.0; }
        if new_owned == total - 1 { return value * 1.5; }
        (new_owned as f64 / total as f64).powi(2) * value
    }

    fn auction_value(&self, animal: &Animal, host: &PlayerId) -> Value {
        let my_gain = self.gain_value(animal, 1);
        let host_threat = self.opponent_threat(host, animal, 1);
        let max_threat: f64 = self.opponents.keys()
            .map(|opp| self.opponent_threat(opp, animal, 1))
            .fold(0.0, f64::max);
        let progress = self.game_progress();
        let base_fraction = 0.4 + progress * 0.4;
        let budget_fraction = (base_fraction * self.session.aggression).min(0.95);
        let spending_limit = (self.wallet.total_money() as f64 * budget_fraction) as Value;
        let raw_value = ((my_gain + host_threat * 0.5 + max_threat * 0.3) * self.session.aggression) as Value;
        raw_value.min(spending_limit)
    }

    // ── Money helpers ──

    fn get_bills_for(&self, amount: Value) -> Vec<Money> {
        if amount == 0 { return vec![]; }
        self.wallet.propose_bill_combinations(amount, false)
            .first().map(|(_, bills)| bills.clone()).unwrap_or_default()
    }

    fn can_pay(&self, amount: Value) -> bool {
        amount == 0 || !self.wallet.propose_bill_combinations(amount, false).is_empty()
    }

    fn highest_bid(bids: &[(PlayerId, Bidding)]) -> Option<(&PlayerId, Value)> {
        bids.iter()
            .filter_map(|(id, b)| match b { Bidding::Bid(v) => Some((id, *v)), _ => None })
            .max_by_key(|(_, v)| *v)
    }

    // ── Trade helpers ──

    fn can_trade_with(&self, opp_id: &PlayerId, animal: &Animal) -> Option<usize> {
        let my_count = self.owned_animals.get(animal).copied().unwrap_or(0);
        if my_count == 0 { return None; }
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(0);
        if my_count >= total { return None; }
        let opp_count = self.opponents.get(opp_id)
            .and_then(|info| info.animals.get(animal).copied()).unwrap_or(0);
        if opp_count == 0 { return None; }
        Some(my_count.min(opp_count))
    }

    fn find_best_trade(&self) -> Option<InitialTrade> {
        let mut best: Option<(f64, InitialTrade)> = None;
        for (opp_id, opp_info) in &self.opponents {
            for animal in self.animal_occurrences.keys() {
                let Some(trade_count) = self.can_trade_with(opp_id, animal) else { continue; };
                let my_gain = self.gain_value(animal, trade_count);
                if my_gain <= 0.0 { continue; }

                let counters_often = self.session.opponent_counters_often(&opp_id);
                let risk_mult = if counters_often {
                    (opp_info.estimated_risk as f64 * 1.3).min(0.9)
                } else {
                    opp_info.estimated_risk as f64
                };
                let opp_spending_power = (opp_info.est_money() as f64 * risk_mult) as Value;
                let offer_amount = (opp_spending_power + 10).min(self.wallet.total_money());
                let bills = self.get_bills_for(offer_amount);

                let cost_penalty = offer_amount as f64 / self.wallet.total_money().max(1) as f64;
                let score = my_gain * (1.0 + 0.5 * (1.0 - cost_penalty));

                if best.as_ref().map_or(true, |(s, _)| score > *s) {
                    best = Some((score, InitialTrade {
                        opponent: opp_id.clone(), animal: *animal,
                        animal_count: trade_count, amount: bills,
                    }));
                }
            }
        }
        best.map(|(_, trade)| trade)
    }

    fn find_any_valid_trade(&self) -> Option<InitialTrade> {
        for (opp_id, _) in &self.opponents {
            for animal in self.animal_occurrences.keys() {
                if let Some(trade_count) = self.can_trade_with(opp_id, animal) {
                    return Some(InitialTrade {
                        opponent: opp_id.clone(), animal: *animal,
                        animal_count: trade_count, amount: vec![],
                    });
                }
            }
        }
        None
    }

    // ── Update handlers ──

    fn absorb_opponents_into_session(&mut self) {
        for (player_id, profile) in &self.opponents {
            let known = self.session.known_opponents
                .entry(player_id.clone()).or_insert_with(KnownOpponent::new);
            let game_data = profile.to_known();
            known.games_seen += 1;
            known.total_bids += game_data.total_bids;
            known.total_bid_value += game_data.total_bid_value;
            known.trades_won += game_data.trades_won;
            known.trades_lost += game_data.trades_lost;
            known.times_exposed += game_data.times_exposed;
            let alpha = 0.3;
            known.estimated_risk = known.estimated_risk * (1.0 - alpha) + profile.estimated_risk * alpha;
            let total_trades = (known.trades_won + known.trades_lost).max(1);
            known.counter_offer_rate = known.trades_won as f32 / total_trades as f32;
        }
    }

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
            AuctionKind::NormalAuction { rounds, from, to, money_transfer } => {
                let animal = *rounds.animal;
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
                            if let Some(info) = self.opponents.get_mut(&to) { info.add_money(total); }
                        } else if to == self.id {
                            self.wallet.deposit(&amount);
                            if let Some(info) = self.opponents.get_mut(&from) {
                                info.add_animal(&animal, 1); info.sub_money(total);
                                info.update_complete_sets(&self.animal_occurrences);
                            }
                        }
                    }
                    MoneyTransfer::Public { card_amount: _, min_value } => {
                        if let Some(info) = self.opponents.get_mut(&from) {
                            info.add_animal(&animal, 1); info.sub_money(min_value);
                            info.update_complete_sets(&self.animal_occurrences);
                        }
                        if let Some(info) = self.opponents.get_mut(&to) { info.add_money(min_value); }
                    }
                }
            }
        }
        self.update_our_sets();
    }

    fn handle_trade_update(&mut self, challenger: PlayerId, opponent: PlayerId, animal: Animal, animal_count: usize, receiver: PlayerId, money_trade: MoneyTrade) {
        let loser = if receiver == challenger { opponent.clone() } else { challenger.clone() };
        if let Some(info) = self.opponents.get_mut(&receiver) { info.trades_won += 1; }
        if let Some(info) = self.opponents.get_mut(&loser) { info.trades_lost += 1; }

        match money_trade {
            MoneyTrade::Private { challenger_card_offer, opponent_card_offer } => {
                if self.id == receiver {
                    *self.owned_animals.entry(animal).or_insert(0) += animal_count;
                    if let Some(info) = self.opponents.get_mut(&loser) { info.remove_animal(&animal, animal_count); info.update_complete_sets(&self.animal_occurrences); }
                } else if self.id == loser {
                    if let Some(c) = self.owned_animals.get_mut(&animal) { *c = c.saturating_sub(animal_count); if *c == 0 { self.owned_animals.remove(&animal); } }
                    if let Some(info) = self.opponents.get_mut(&receiver) { info.add_animal(&animal, animal_count); info.update_complete_sets(&self.animal_occurrences); }
                } else {
                    if let Some(info) = self.opponents.get_mut(&receiver) { info.add_animal(&animal, animal_count); info.update_complete_sets(&self.animal_occurrences); }
                    if let Some(info) = self.opponents.get_mut(&loser) { info.remove_animal(&animal, animal_count); info.update_complete_sets(&self.animal_occurrences); }
                }
                if self.id == challenger {
                    let _ = self.wallet.withdraw(&challenger_card_offer);
                    if let Some(o) = opponent_card_offer { self.wallet.deposit(&o); }
                } else if self.id == opponent {
                    self.wallet.deposit(&challenger_card_offer);
                    if let Some(o) = opponent_card_offer { let _ = self.wallet.withdraw(&o); }
                }
            }
            MoneyTrade::Public { .. } => {
                if let Some(info) = self.opponents.get_mut(&receiver) { info.add_animal(&animal, animal_count); info.update_complete_sets(&self.animal_occurrences); }
                if let Some(info) = self.opponents.get_mut(&loser) { info.remove_animal(&animal, animal_count); info.update_complete_sets(&self.animal_occurrences); }
            }
        }
        self.update_our_sets();
    }

    fn handle_start(&mut self, wallet: Wallet, players_in_turn_order: Vec<PlayerId>, animals: Vec<AnimalSet>) {
        self.absorb_opponents_into_session();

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
            self.animal_occurrences.insert(*set.animal(), set.occurrences());
            self.total_animal_value += set.animal().value();
            self.total_cards += set.occurrences();
        }

        for player in &players_in_turn_order {
            if *player != self.id {
                let mut profile = OpponentProfile::new(initial_money);
                if let Some(known) = self.session.known_opponents.get(player) {
                    profile.estimated_risk = known.estimated_risk;
                }
                self.opponents.insert(player.clone(), profile);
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
        for info in self.opponents.values_mut() { info.add_money(money); }
    }
}

impl PlayerActions for NivBot {
    fn _draw_or_trade(&mut self) -> PlayerTurnDecision {
        if let Some(trade) = self.find_best_trade() {
            if self.gain_value(&trade.animal, trade.animal_count) > 0.5 {
                return PlayerTurnDecision::Trade(trade);
            }
        }
        PlayerTurnDecision::Draw()
    }

    fn _trade(&mut self) -> InitialTrade {
        self.find_best_trade()
            .or_else(|| self.find_any_valid_trade())
            .unwrap_or_else(|| {
                let opp_id = self.opponents.keys().next().cloned().unwrap_or_default();
                let animal = self.owned_animals.keys().next().copied().unwrap_or_else(|| Animal::new(0));
                InitialTrade { opponent: opp_id, animal, animal_count: 1, amount: vec![] }
            })
    }

    fn _provide_bidding(&mut self, state: AuctionRound) -> Bidding {
        let animal = &*state.animal;
        if let Some((bidder, _)) = Self::highest_bid(&state.bids) {
            if *bidder == self.id { return Bidding::Pass(); }
        }
        let current_price = Self::highest_bid(&state.bids).map(|(_, v)| v).unwrap_or(0);
        let my_bid = (current_price / 10) * 10 + 10;

        let mut max_willing = self.auction_value(animal, &state.host);

        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);

        // One card from completing: go all-in
        if owned + 1 >= total && owned > 0 {
            max_willing = (self.wallet.total_money() as f64 * 0.85) as Value;
        }

        // Defensive: block opponent from completing
        let defensive = self.opponents.iter().any(|(_, info)| {
            let o = info.animals.get(animal).copied().unwrap_or(0);
            o + 1 >= total && o > 0
        });
        if defensive && max_willing < my_bid {
            max_willing = (self.wallet.total_money() as f64 * 0.5) as Value;
        }

        if my_bid > 0 && my_bid <= max_willing && self.can_pay(my_bid) {
            Bidding::Bid(my_bid)
        } else {
            Bidding::Pass()
        }
    }

    fn _buy_or_sell(&mut self, state: AuctionRound) -> AuctionDecision {
        let animal = &*state.animal;
        let price = Self::highest_bid(&state.bids).map(|(_, v)| v).unwrap_or(0);
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);

        if owned + 1 >= total && owned > 0 && self.can_pay(price) { return AuctionDecision::Buy(); }
        if (self.gain_value(animal, 1) as Value) > price && self.can_pay(price) { return AuctionDecision::Buy(); }

        if let Some((buyer_id, _)) = Self::highest_bid(&state.bids) {
            if self.opponent_threat(buyer_id, animal, 1) > animal.value() as f64 * 2.0 && self.can_pay(price) {
                return AuctionDecision::Buy();
            }
        }
        AuctionDecision::Sell()
    }

    fn _send_money_to_player(&mut self, _player: &PlayerId, amount: Value) -> SendMoney {
        if amount == 0 { return SendMoney::Amount(vec![]); }
        let bills = self.get_bills_for(amount);
        if bills.is_empty() { SendMoney::WasBluff() } else { SendMoney::Amount(bills) }
    }

    fn _respond_to_trade(&mut self, offer: TradeOffer) -> TradeOpponentDecision {
        let animal = &offer.animal;
        let count = offer.animal_count;
        let owned = self.owned_animals.get(animal).copied().unwrap_or(0);
        let total = self.animal_occurrences.get(animal).copied().unwrap_or(1);

        // Protect near-complete sets
        if owned >= total - 1 && owned > 0 {
            let bills = self.get_bills_for((self.wallet.total_money() as f64 * 0.8) as Value);
            if !bills.is_empty() && self.wallet.check_if_exact(&bills) {
                return TradeOpponentDecision::CounterOffer(bills);
            }
        }

        // Block challenger from completing
        let ch_owned = self.opponents.get(&offer.challenger)
            .and_then(|i| i.animals.get(animal).copied()).unwrap_or(0);
        if ch_owned + count >= total && ch_owned > 0 {
            let bills = self.get_bills_for((self.wallet.total_money() as f64 * 0.7) as Value);
            if !bills.is_empty() && self.wallet.check_if_exact(&bills) {
                return TradeOpponentDecision::CounterOffer(bills);
            }
        }

        let my_loss = self.loss_value(animal, count);
        let threat = self.opponent_threat(&offer.challenger, animal, count);
        if my_loss > animal.value() as f64 * 0.5 || threat > animal.value() as f64 {
            let budget = (my_loss.max(threat) * 0.5) as Value;
            let budget = budget.min(self.wallet.total_money() / 2);
            if budget > 0 {
                let bills = self.get_bills_for(budget);
                if !bills.is_empty() && self.wallet.check_if_exact(&bills) {
                    return TradeOpponentDecision::CounterOffer(bills);
                }
            }
        }

        TradeOpponentDecision::Accept()
    }

    fn _receive_game_update(&mut self, update: GameUpdate) -> NoAction {
        match update {
            GameUpdate::Auction(k) => self.handle_auction_update(k),
            GameUpdate::Trade { challenger, opponent, animal, animal_count, receiver, money_trade }
                => self.handle_trade_update(challenger, opponent, animal, animal_count, receiver, money_trade),
            GameUpdate::Start { wallet, players_in_turn_order, animals }
                => self.handle_start(wallet, players_in_turn_order, animals),
            GameUpdate::End { ranking, illegal_moves_made } => {
                self.session.record_game(&ranking, &self.id, illegal_moves_made.len(), &self.game_mode);
                self.absorb_opponents_into_session();
                self.session.save(&self.session_name);
                SessionData::write_index();
                println!(
                    "Game #{} | Win rate: {:.0}% | Aggression: {:.2} | Ranking: {:?}",
                    self.session.games_played(), self.session.win_rate() * 100.0,
                    self.session.aggression, ranking
                );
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
