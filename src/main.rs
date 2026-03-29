mod bot;
mod exploit_bot;
mod session;

use bot::NivBot;
use kuh_handel_lib::client::Client;
use session::SessionData;
use std::io::{self, Write};

fn get_session_name() -> String {
    std::env::var("SESSION").unwrap_or_else(|_| "default".to_string())
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    let name = std::env::var("BOT_NAME").expect("BOT_NAME not set");
    let token = std::env::var("BOT_TOKEN").expect("BOT_TOKEN not set");
    let server_url = std::env::var("SERVER_URL").expect("SERVER_URL not set");
    let mode = std::env::var("MODE").unwrap_or_else(|_| "normal".to_string());

    match mode.as_str() {
        "auto" => run_auto(name, token, server_url).await,
        "reset" => {
            let sn = get_session_name();
            let session = SessionData::new(&name);
            session.save(&sn);
            println!("Session '{}' reset.", sn);
        }
        "list" => {
            let sessions = SessionData::list_sessions();
            if sessions.is_empty() {
                println!("No sessions found.");
            } else {
                for s in &sessions {
                    let data = SessionData::load(s);
                    println!(
                        "  {} — {} games, {:.0}% win rate",
                        s,
                        data.games_played(),
                        data.win_rate() * 100.0
                    );
                }
            }
        }
        _ => run_interactive(name, token, server_url).await,
    }
}

async fn run_interactive(name: String, token: String, server_url: String) {
    let sn = get_session_name();
    let session = SessionData::load(&sn);
    let game_type =
        std::env::var("GAME_TYPE").unwrap_or_else(|_| "server_bot_game".to_string());

    println!(
        "Session '{}': {} games, {:.0}% win rate",
        sn,
        session.games_played(),
        session.win_rate() * 100.0
    );

    let bot = NivBot::new(name.clone(), session, game_type.clone(), sn);
    let mut client = Client::new(name, token, Box::new(bot), server_url, true);

    loop {
        print!("\n[Enter] play ({}), 'q' quit: ", game_type);
        io::stdout().flush().unwrap();

        let mut input = String::new();
        io::stdin().read_line(&mut input).unwrap();
        if input.trim() == "q" {
            break;
        }

        client.play_one_round(game_type.clone()).await;
    }
}

async fn run_auto(name: String, token: String, server_url: String) {
    let sn = get_session_name();
    let session = SessionData::load(&sn);
    let game_type =
        std::env::var("GAME_TYPE").unwrap_or_else(|_| "server_bot_game".to_string());
    let count: usize = std::env::var("GAME_COUNT")
        .unwrap_or_else(|_| "10".to_string())
        .parse()
        .unwrap_or(10);

    println!(
        "Session '{}': {} games, {:.0}% win rate | Playing {} x {}",
        sn,
        session.games_played(),
        session.win_rate() * 100.0,
        count,
        game_type
    );

    let bot = NivBot::new(name.clone(), session, game_type.clone(), sn);
    let mut client = Client::new(name, token, Box::new(bot), server_url, true);

    for i in 1..=count {
        println!("\n--- Game {}/{} ---", i, count);
        client.play_one_round(game_type.clone()).await;
    }
}
