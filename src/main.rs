mod bot;
mod exploit_bot;
mod session;

use bot::NivBot;
use kuh_handel_lib::client::Client;
use session::SessionData;
use std::io::{self, Write};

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
            let session = SessionData::new(&name);
            session.save();
            println!("Session reset.");
        }
        _ => run_interactive(name, token, server_url).await,
    }
}

async fn run_interactive(name: String, token: String, server_url: String) {
    let session = SessionData::load();
    let game_type =
        std::env::var("GAME_TYPE").unwrap_or_else(|_| "server_bot_game".to_string());

    println!(
        "Session loaded: {} games played, {:.0}% win rate",
        session.games_played(),
        session.win_rate() * 100.0
    );

    let bot = NivBot::new(name.clone(), session, game_type.clone());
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
    let session = SessionData::load();
    let game_type =
        std::env::var("GAME_TYPE").unwrap_or_else(|_| "server_bot_game".to_string());
    let count: usize = std::env::var("GAME_COUNT")
        .unwrap_or_else(|_| "10".to_string())
        .parse()
        .unwrap_or(10);

    println!(
        "Session: {} games, {:.0}% win rate | Playing {} x {}",
        session.games_played(),
        session.win_rate() * 100.0,
        count,
        game_type
    );

    let bot = NivBot::new(name.clone(), session, game_type.clone());
    let mut client = Client::new(name, token, Box::new(bot), server_url, true);

    for i in 1..=count {
        println!("\n--- Game {}/{} ---", i, count);
        client.play_one_round(game_type.clone()).await;
    }
}
