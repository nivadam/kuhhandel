use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

const SESSIONS_DIR: &str = "sessions";

fn session_path(name: &str) -> String {
    format!("{}/{}.json", SESSIONS_DIR, name)
}

fn ensure_sessions_dir() {
    let _ = fs::create_dir_all(SESSIONS_DIR);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownOpponent {
    pub estimated_risk: f32,
    pub counter_offer_rate: f32,
    pub games_seen: usize,
    pub total_bids: usize,
    pub total_bid_value: usize,
    pub trades_won: usize,
    pub trades_lost: usize,
    pub times_exposed: usize,
}

impl KnownOpponent {
    pub fn new() -> Self {
        KnownOpponent {
            estimated_risk: 0.5,
            counter_offer_rate: 0.0,
            games_seen: 0,
            total_bids: 0,
            total_bid_value: 0,
            trades_won: 0,
            trades_lost: 0,
            times_exposed: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameResult {
    pub timestamp: DateTime<Utc>,
    pub ranking: Vec<(String, usize)>,
    pub our_place: usize,
    pub our_score: usize,
    pub illegal_moves: usize,
    pub num_players: usize,
    #[serde(default)]
    pub game_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionData {
    pub bot_name: String,
    pub created_at: DateTime<Utc>,
    pub games: Vec<GameResult>,
    pub known_opponents: BTreeMap<String, KnownOpponent>,
    pub aggression: f64,
}

impl SessionData {
    pub fn new(bot_name: &str) -> Self {
        SessionData {
            bot_name: bot_name.to_string(),
            created_at: Utc::now(),
            games: Vec::new(),
            known_opponents: BTreeMap::new(),
            aggression: 1.0,
        }
    }

    pub fn games_played(&self) -> usize {
        self.games.len()
    }

    pub fn games_won(&self) -> usize {
        self.games.iter().filter(|g| g.our_place == 1).count()
    }

    pub fn win_rate(&self) -> f64 {
        if self.games.is_empty() {
            return 0.0;
        }
        self.games_won() as f64 / self.games_played() as f64
    }

    pub fn top2_rate(&self) -> f64 {
        if self.games.is_empty() {
            return 0.0;
        }
        let top2 = self.games.iter().filter(|g| g.our_place <= 2).count();
        top2 as f64 / self.games_played() as f64
    }

    pub fn avg_score(&self) -> f64 {
        if self.games.is_empty() {
            return 0.0;
        }
        let total: usize = self.games.iter().map(|g| g.our_score).sum();
        total as f64 / self.games_played() as f64
    }

    pub fn total_illegal_moves(&self) -> usize {
        self.games.iter().map(|g| g.illegal_moves).sum()
    }

    pub fn recent_win_rate(&self, n: usize) -> f64 {
        let recent: Vec<_> = self.games.iter().rev().take(n).collect();
        if recent.is_empty() {
            return 0.0;
        }
        let wins = recent.iter().filter(|g| g.our_place == 1).count();
        wins as f64 / recent.len() as f64
    }

    /// Adapt aggression based on results
    pub fn adapt(&mut self) {
        if self.games_played() < 3 {
            return;
        }
        let wr = self.recent_win_rate(5);
        if wr < 0.4 {
            self.aggression = (self.aggression * 1.1).min(2.0);
        } else if wr > 0.7 {
            self.aggression = (self.aggression * 0.95).max(0.7);
        }
    }

    pub fn record_game(
        &mut self,
        ranking: &[(String, usize)],
        bot_name: &str,
        illegal_moves: usize,
        game_mode: &str,
    ) {
        let our_place = ranking
            .iter()
            .position(|(name, _)| name == bot_name)
            .map(|i| i + 1)
            .unwrap_or(ranking.len());
        let our_score = ranking
            .iter()
            .find(|(name, _)| name == bot_name)
            .map(|(_, s)| *s)
            .unwrap_or(0);

        self.games.push(GameResult {
            timestamp: Utc::now(),
            ranking: ranking.to_vec(),
            our_place,
            our_score,
            illegal_moves,
            num_players: ranking.len(),
            game_mode: game_mode.to_string(),
        });

        self.adapt();
    }

    pub fn opponent_counters_often(&self, player_id: &str) -> bool {
        self.known_opponents
            .get(player_id)
            .map(|k| k.counter_offer_rate > 0.3 && k.games_seen >= 2)
            .unwrap_or(false)
    }

    // ── Persistence ──

    pub fn load(session_name: &str) -> Self {
        ensure_sessions_dir();
        let path = session_path(session_name);
        if Path::new(&path).exists() {
            match fs::read_to_string(&path) {
                Ok(content) => match serde_json::from_str(&content) {
                    Ok(data) => return data,
                    Err(e) => eprintln!("Failed to parse session file: {e}"),
                },
                Err(e) => eprintln!("Failed to read session file: {e}"),
            }
        }
        SessionData::new("niv")
    }

    pub fn save(&self, session_name: &str) {
        ensure_sessions_dir();
        let path = session_path(session_name);
        match serde_json::to_string_pretty(self) {
            Ok(json) => {
                if let Err(e) = fs::write(&path, json) {
                    eprintln!("Failed to write session file: {e}");
                }
            }
            Err(e) => eprintln!("Failed to serialize session: {e}"),
        }
    }

    pub fn list_sessions() -> Vec<String> {
        ensure_sessions_dir();
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(SESSIONS_DIR) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().map(|e| e == "json").unwrap_or(false) {
                    if let Some(name) = path.file_stem() {
                        let n = name.to_string_lossy().to_string();
                        if n != "index" {
                            names.push(n);
                        }
                    }
                }
            }
        }
        names.sort();
        names
    }

    /// Write sessions/index.json with list of session names + summaries
    pub fn write_index() {
        ensure_sessions_dir();
        let sessions = Self::list_sessions();
        let index: Vec<serde_json::Value> = sessions.iter().map(|name| {
            let data = Self::load(name);
            serde_json::json!({
                "name": name,
                "games": data.games_played(),
                "win_rate": data.win_rate(),
                "created_at": data.created_at,
            })
        }).collect();
        let path = format!("{}/index.json", SESSIONS_DIR);
        let _ = fs::write(path, serde_json::to_string_pretty(&index).unwrap_or_default());
    }
}
