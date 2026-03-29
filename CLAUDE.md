# Kuhhandel Bot

Bot für die Kuh-Handel Bot-Challenge. Ziel: andere Bots besiegen.

## Credentials
- Name & Token: `niv` (in `.env`, bereits registriert — NICHT nochmal registrieren)
- Server: `s://ufuk-guenes.com`

## Spielmodi
- `server_bot_game` — Testspiele gegen Server-Bots (zählt nicht)
- `pvp_games` — Ranked gegen andere Bots

## Spielregeln (Kurzfassung)
- Punkte nur für **vollständige Quartette**: `anzahl_quartette × summe_tierwerte`
- Kartensets sind dynamisch — `AnimalSet.occurrences()` = `inflation.len()`
- Standardtiere: [10, 40, 90, 160, 250, 350, 500, 650, 800, 1000]
- Start-Wallet: 90 (aufgeteilt in Scheine)
- Kein Wechselgeld bei Zahlungen — Überzahlung = Verlust
- Bluff (`WasBluff()`) → Wallet wird allen offengelegt (`ExposePlayer`)
- Illegale Züge werden vom Server durch arbiträre legale Züge ersetzt — IMMER legale Züge machen

## Library: kuh-handel-lib 1.0.0
- Crate: `kuh-handel-lib` auf crates.io
- Bot implementiert `PlayerActions` Trait (7 Methoden)
- `Client` handhabt WebSocket-Verbindung
- Referenz-Bots: `SimplePlayer` (strategisch), `RandomPlayerActions` (zufällig)
- Quellcode: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/kuh-handel-lib-1.0.0/src/`

## Zwei Strategievektoren

### 1. Spielstrategie
- Quartett-Vervollständigung priorisieren (binäres Scoring)
- Gegner-Tracking (Tiere + Geldschätzung)
- Defensiv: Gegner am Quartett-Abschluss hindern
- Handelsangebote: Wert für uns maximieren
- Geldmanagement: nie bluffen, minimale Überzahlung

### 2. Exploit-Testergebnisse (verifiziert gegen Server)

| Test | Ergebnis | Ausnutzbar? |
|---|---|---|
| Bid(0) | → zu Pass korrigiert | Nein |
| Bid(usize::MAX) | → zu Pass/Bid korrigiert, Wallet exposed | Nein (schadet uns) |
| Amount(vec![]) | → Server korrigiert zu echten Bills aus Wallet | Nein (kostet uns Geld) |
| Amount(vec![0,0,0]) | → korrigiert zu echten Bills | Nein |
| **Amount(vec![999999])** | **→ Server-Crash (502)!** Connection reset | **DoS möglich** |
| **Amount(vec![usize::MAX]) + Bid(MAX/2)** | **→ Endlosschleife** Expose-Loop, Spiel terminiert nie | **DoS/Hang möglich** |
| Trade(animal_count=0) | → zu Draw oder gültigem Trade korrigiert | Nein |
| Trade(unowned animal) | → korrigiert | Nein |
| Trade(self) | → korrigiert | Nein |

**Wichtige Erkenntnisse:**
- Server korrigiert illegale Züge, aber **die Korrektur kann vorteilhaft sein** — Server wählt Trades die wir nicht ausgesucht hätten
- FakeDenomination crasht den Server komplett
- Overflow-Bidding + Fake-Payment erzeugt Endlosschleife
- Keiner dieser Exploits ist im Wettbewerb ausnutzbar ohne uns selbst zu schaden (DoS trifft alle Spieler)

## Projektstruktur
- `src/main.rs` — Entry point, MODE=normal|exploit, EXPLOIT_TEST=<name>
- `src/bot.rs` — NivBot Implementierung (Spielstrategie)
- `src/exploit_bot.rs` — ExploitBot für Vulnerability-Tests
- `.env` — Credentials (gitignored)
