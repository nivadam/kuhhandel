mod bot;

use bot::NivBot;
use kuh_handel_lib::client::Client;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    let name = std::env::var("BOT_NAME").expect("BOT_NAME not set");
    let token = std::env::var("BOT_TOKEN").expect("BOT_TOKEN not set");
    let server_url = std::env::var("SERVER_URL").expect("SERVER_URL not set");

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
