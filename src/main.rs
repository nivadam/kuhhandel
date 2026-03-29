mod bot;
mod exploit_bot;

use bot::NivBot;
use exploit_bot::{ExploitBot, ExploitTest};
use kuh_handel_lib::client::Client;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    let name = std::env::var("BOT_NAME").expect("BOT_NAME not set");
    let token = std::env::var("BOT_TOKEN").expect("BOT_TOKEN not set");
    let server_url = std::env::var("SERVER_URL").expect("SERVER_URL not set");
    let mode = std::env::var("MODE").unwrap_or_else(|_| "normal".to_string());

    match mode.as_str() {
        "exploit" => {
            let test_name = std::env::var("EXPLOIT_TEST").unwrap_or_else(|_| "all".to_string());
            run_exploit_tests(name, token, server_url, &test_name).await;
        }
        _ => run_normal(name, token, server_url).await,
    }
}

async fn run_normal(name: String, token: String, server_url: String) {
    let bot = NivBot::new(name.clone());
    let mut client = Client::new(name, token, Box::new(bot), server_url, true);

    loop {
        let game_type =
            std::env::var("GAME_TYPE").unwrap_or_else(|_| "server_bot_game".to_string());
        println!("Joining game: {game_type}");
        client.play_one_round(game_type).await;
        println!("---");
    }
}

async fn run_exploit_tests(name: String, token: String, server_url: String, test_filter: &str) {
    let tests: Vec<ExploitTest> = if test_filter == "all" {
        ExploitTest::all()
    } else {
        ExploitTest::all()
            .into_iter()
            .filter(|t| format!("{:?}", t).to_lowercase().contains(&test_filter.to_lowercase()))
            .collect()
    };

    for test in tests {
        println!("\n============================================================");
        println!(">>> TESTING: {:?}", test);
        println!("============================================================\n");

        let mut bot = ExploitBot::new(name.clone());
        bot.test = test;

        let mut client = Client::new(
            name.clone(),
            token.clone(),
            Box::new(bot),
            server_url.clone(),
            true,
        );

        client.play_one_round("server_bot_game".to_string()).await;
    }

    println!("\n\nAll exploit tests completed!");
}
