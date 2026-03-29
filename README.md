# Kuhhandel Bot

A competitive bot for the [Kuh-Handel](https://crates.io/crates/kuh-handel-lib) card game challenge. Plays against other bots over WebSocket, with adaptive strategy, opponent profiling, cross-game session learning, and a live web dashboard.

## Quick Start

```bash
# 1. Configure credentials
cp .env.example .env   # then edit with your bot name/token

# 2. Play test games
cargo run --bin kuhhandel

# 3. (Optional) Start the web dashboard in another terminal
cd web && npm install && npm run dev
# Open http://localhost:5173
```

## Usage

All configuration is done through environment variables. A `.env` file is loaded automatically.

### Running Games

```bash
# Interactive mode (default) — press Enter to start each game
cargo run --bin kuhhandel

# Auto mode — play N games without stopping
MODE=auto GAME_COUNT=20 cargo run --bin kuhhandel

# PvP (ranked) games
GAME_TYPE=pvp_games cargo run --bin kuhhandel

# Combine freely
SESSION=pvp-run1 MODE=auto GAME_COUNT=50 GAME_TYPE=pvp_games cargo run --bin kuhhandel
```

### Sessions

Sessions persist game results, opponent profiles, and adaptive parameters to disk as JSON files in `sessions/`.

```bash
# Use a named session (default: "default")
SESSION=my-session cargo run --bin kuhhandel

# List all sessions with stats
MODE=list cargo run --bin kuhhandel

# Reset a session
SESSION=my-session MODE=reset cargo run --bin kuhhandel
```

### Environment Variables

| Variable | Default | Description |
|---|---|---|
| `BOT_NAME` | *(required)* | Bot name for the server |
| `BOT_TOKEN` | *(required)* | Auth token |
| `SERVER_URL` | *(required)* | Server URL (e.g. `s://ufuk-guenes.com`) |
| `MODE` | `normal` | `normal` (interactive), `auto` (batch), `reset`, `list` |
| `GAME_TYPE` | `server_bot_game` | `server_bot_game` (test) or `pvp_games` (ranked) |
| `GAME_COUNT` | `10` | Number of games in auto mode |
| `SESSION` | `default` | Session name (maps to `sessions/<name>.json`) |

### Web Dashboard

The React dashboard reads session files directly (via symlink into `web/public/sessions/`).

```bash
cd web && npm run dev
```

Features:
- **Session picker** — switch between sessions
- **Mode filter** — filter by test/pvp games
- **Win rate trend** — rolling 3-game win rate chart
- **Score per game** — bar chart
- **Game history** — place, score, player count, mode
- **Known opponents** — estimated risk, games seen

Auto-refreshes every 3 seconds.

## Strategy

The bot's strategy is built around two principles: *only complete sets score*, and *multiple sets multiply the total*. Every decision is made through this lens.

### Scoring Model

Kuhhandel's scoring is binary: you get `number_of_complete_sets * sum_of_set_values`. Partial collections are worth exactly zero. This means:

- Going from 3/4 to 4/4 of a 500-value animal is worth far more than going from 0/4 to 1/4
- Having three complete small sets beats having one incomplete large set

### Animal Valuation

Every animal is valued dynamically using a **completion multiplier**:

| Cards Owned | Multiplier | Meaning |
|---|---|---|
| 0 of N | 0.1x | Nearly worthless |
| ... | (owned/total)^2 * 2.0 | Quadratic scaling |
| N-2 of N | 1.5x | Getting interesting |
| N-1 of N | 5.0x | One card away — very high value |
| N of N | 10.0x | Complete set |

When completing a set, the gain is multiplied by `(current_complete_sets + 1)` to account for the scoring multiplier effect.

### Decision Logic

**Draw vs Trade** — Trade whenever there's a legal trade with gain value > 0.5. Otherwise draw a new card (triggering an auction). Trades are preferred because they're more controlled than auctions.

**Trading** — All possible trades are scored by `gain_value * (1 + 0.5 * (1 - cost_penalty))`. The bot picks the highest-scoring legal trade. The money offered is calibrated to the opponent's estimated spending power: `opponent_estimated_money * opponent_risk_factor + 10`. If session data indicates the opponent frequently counter-offers, the offer is raised by 30%.

**Auction Bidding** — The maximum bid is determined by:
1. **Our gain value** for the animal
2. **Host threat** — how much the host benefits from keeping it (weighted 0.5)
3. **Max opponent threat** — highest threat from any opponent (weighted 0.3)
4. **Dynamic budget** — spending limit scales from 40% to 80% of wallet as the game progresses, multiplied by the session's adaptive aggression factor

Two overrides:
- **Completion bid**: If we're one card from completing a set, bid up to 85% of wallet
- **Defensive bid**: If any opponent is one card from completing, bid up to 50% of wallet to block them

**Buy vs Sell (as auctioneer)** — Buy if:
1. It completes a set and we can afford it, OR
2. Our gain value exceeds the price, OR
3. Selling would let an opponent complete a set (threat > 2x animal value) and we can afford to buy instead

Otherwise sell and pocket the money.

**Respond to Trade** — Counter-offer (try to keep our cards) if:
1. We're one card from completing this set (bid 80% wallet)
2. The challenger would complete a set (bid 70% wallet)
3. The loss is significant or the threat is high (bid proportionally)

Otherwise accept to save money.

**Send Money** — Always pay the minimum bill combination using `propose_bill_combinations()`. Never bluff — wallet exposure is too costly for the information it gives opponents.

### Opponent Modeling

Each opponent is tracked per-game with:
- **Animal holdings** — exact cards from game updates
- **Money range** — `[min, max]` estimated wallet (narrows after observed transactions, exact after exposure)
- **Bid behavior** — all bids are recorded; `estimated_risk = avg_bid / est_wallet`
- **Trade behavior** — wins and losses tracked to estimate counter-offer tendency
- **Complete sets** — tracked to assess threat level

### Session Learning

Across games within a session:

**Opponent Profiles** persist between games. When the same opponent appears again, their risk estimate from previous games is used as a prior (exponential moving average, alpha=0.3). The bot adapts money offers based on whether an opponent historically counter-offers or accepts.

**Aggression Adaptation** — A session-wide aggression multiplier (default 1.0) scales bidding budgets and valuations:
- Win rate < 40% over last 5 games: aggression increases by 10% (up to 2.0x)
- Win rate > 70% over last 5 games: aggression decreases by 5% (down to 0.7x)
- Between 40-70%: no change

This means the bot automatically shifts to more aggressive play when losing and more conservative play when comfortably winning.

### Legality Guarantees

The bot validates every move before sending:
- Trades are checked for: we own the animal, opponent owns the animal, count is valid, bills exist in our wallet
- Bids are checked for: can afford, positive amount, not already highest bidder
- Payments use `propose_bill_combinations` which only returns valid denominations from our wallet
- The bot never sends `WasBluff()` strategically — only when genuinely unable to pay

The server replaces illegal moves with arbitrary legal ones, which can be harmful. Zero illegal moves is a hard requirement.

## Project Structure

```
src/
  main.rs          — CLI entry point, mode switching
  bot.rs           — NivBot: game strategy, opponent tracking, decisions
  session.rs       — Session persistence (JSON), cross-game learning
  exploit_bot.rs   — Vulnerability test bot (for research)
web/
  src/App.tsx      — React dashboard
  src/App.css      — Styles
sessions/          — Persisted session JSON files
.env               — Credentials (gitignored)
```

## Architecture

```
┌──────────────────┐     WebSocket/JSON      ┌──────────────┐
│   Game Server    │◄──────────────────────►  │    Client    │
│ (ufuk-guenes.com)│                          │ (kuh-handel- │
└──────────────────┘                          │     lib)     │
                                              └──────┬───────┘
                                                     │
                                              ┌──────▼───────┐
                                              │    NivBot     │
                                              │ PlayerActions │
                                              │    trait      │
                                              └──────┬───────┘
                                                     │
                                              ┌──────▼───────┐
                                              │   Session     │
                                              │  (JSON disk)  │
                                              └──────┬───────┘
                                                     │ symlink
                                              ┌──────▼───────┐
                                              │  Web Dashboard│
                                              │  (React/Vite) │
                                              └──────────────┘
```

The `kuh-handel-lib` crate handles WebSocket communication. The bot only implements 7 methods on the `PlayerActions` trait. The session file is written after each game and read by the web UI independently.
