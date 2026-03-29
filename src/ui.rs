mod session;

use std::{io, time::{Duration, Instant}};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    execute,
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    symbols,
    text::{Line, Span},
    widgets::{Axis, Block, Borders, Chart, Dataset, GraphType, List, ListItem, Paragraph},
    Terminal,
};
use session::SessionData;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let tick_rate = Duration::from_secs(2);
    let mut last_tick = Instant::now();

    loop {
        let session = SessionData::load();

        terminal.draw(|f| draw_ui(f, &session))?;

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press && (key.code == KeyCode::Char('q') || key.code == KeyCode::Esc) {
                    break;
                }
            }
        }
        if last_tick.elapsed() >= tick_rate {
            last_tick = Instant::now();
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    Ok(())
}

fn draw_ui(f: &mut ratatui::Frame, session: &SessionData) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7),   // Stats header
            Constraint::Length(12),  // Win rate chart
            Constraint::Min(5),     // Game history + opponents
        ])
        .split(f.area());

    draw_header(f, chunks[0], session);
    draw_chart(f, chunks[1], session);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(chunks[2]);

    draw_game_history(f, bottom[0], session);
    draw_opponents(f, bottom[1], session);
}

fn draw_header(f: &mut ratatui::Frame, area: Rect, s: &SessionData) {
    let win_pct = if s.games_played() > 0 { format!("{:.0}%", s.win_rate() * 100.0) } else { "-".into() };
    let top2_pct = if s.games_played() > 0 { format!("{:.0}%", s.top2_rate() * 100.0) } else { "-".into() };
    let recent = if s.games_played() >= 5 { format!("{:.0}%", s.recent_win_rate(5) * 100.0) } else { "-".into() };

    let win_color = if s.win_rate() >= 0.6 { Color::Green } else if s.win_rate() >= 0.4 { Color::Yellow } else { Color::Red };

    let text = vec![
        Line::from(vec![
            Span::styled("  Bot: ", Style::default().fg(Color::DarkGray)),
            Span::styled(&s.bot_name, Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::raw("    "),
            Span::styled("Games: ", Style::default().fg(Color::DarkGray)),
            Span::styled(s.games_played().to_string(), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled("  Wins: ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("{} ({})", s.games_won(), win_pct), Style::default().fg(win_color).add_modifier(Modifier::BOLD)),
            Span::raw("    "),
            Span::styled("Top 2: ", Style::default().fg(Color::DarkGray)),
            Span::styled(top2_pct, Style::default().fg(Color::White)),
            Span::raw("    "),
            Span::styled("Last 5: ", Style::default().fg(Color::DarkGray)),
            Span::styled(recent, Style::default().fg(Color::White)),
        ]),
        Line::from(vec![
            Span::styled("  Avg Score: ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("{:.0}", s.avg_score()), Style::default().fg(Color::White)),
            Span::raw("    "),
            Span::styled("Aggression: ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("{:.2}", s.aggression), Style::default().fg(Color::Magenta)),
            Span::raw("    "),
            Span::styled("Illegal: ", Style::default().fg(Color::DarkGray)),
            Span::styled(s.total_illegal_moves().to_string(), Style::default().fg(if s.total_illegal_moves() == 0 { Color::Green } else { Color::Red })),
        ]),
        Line::from(vec![
            Span::styled("  Known Opponents: ", Style::default().fg(Color::DarkGray)),
            Span::styled(s.known_opponents.len().to_string(), Style::default().fg(Color::White)),
        ]),
    ];

    let block = Block::default().borders(Borders::ALL).title(" Kuhhandel Session ");
    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(paragraph, area);
}

fn draw_chart(f: &mut ratatui::Frame, area: Rect, s: &SessionData) {
    if s.games.is_empty() {
        let block = Block::default().borders(Borders::ALL).title(" Win Rate Trend ");
        let p = Paragraph::new("  No games yet. Start playing!").block(block).style(Style::default().fg(Color::DarkGray));
        f.render_widget(p, area);
        return;
    }

    // Rolling win rate over games (window of 3)
    let window = 3;
    let data_points: Vec<(f64, f64)> = (0..s.games.len())
        .map(|i| {
            let start = i.saturating_sub(window - 1);
            let slice = &s.games[start..=i];
            let wins = slice.iter().filter(|g| g.our_place == 1).count();
            (i as f64, wins as f64 / slice.len() as f64 * 100.0)
        })
        .collect();

    let datasets = vec![
        Dataset::default()
            .name("Win %")
            .marker(symbols::Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(Color::Cyan))
            .data(&data_points),
    ];

    let x_max = s.games.len().max(1) as f64;
    let chart = Chart::new(datasets)
        .block(Block::default().borders(Borders::ALL).title(" Win Rate Trend (rolling 3) "))
        .x_axis(Axis::default()
            .title("Game")
            .bounds([0.0, x_max])
            .labels(vec![
                Span::raw("0"),
                Span::raw(format!("{}", s.games.len())),
            ]))
        .y_axis(Axis::default()
            .title("%")
            .bounds([0.0, 100.0])
            .labels(vec![
                Span::raw("0"),
                Span::raw("50"),
                Span::raw("100"),
            ]));
    f.render_widget(chart, area);
}

fn draw_game_history(f: &mut ratatui::Frame, area: Rect, s: &SessionData) {
    let items: Vec<ListItem> = s.games.iter().rev().take(20).enumerate().map(|(i, g)| {
        let game_num = s.games.len() - i;
        let place_style = match g.our_place {
            1 => Style::default().fg(Color::Green).add_modifier(Modifier::BOLD),
            2 => Style::default().fg(Color::Yellow),
            _ => Style::default().fg(Color::Red),
        };
        let medal = match g.our_place { 1 => "W", 2 => "2", 3 => "3", _ => "-" };

        ListItem::new(Line::from(vec![
            Span::styled(format!(" #{:<3}", game_num), Style::default().fg(Color::DarkGray)),
            Span::styled(format!("[{}]", medal), place_style),
            Span::raw(" "),
            Span::styled(format!("{:>5} pts", g.our_score), Style::default().fg(Color::White)),
            Span::raw("  "),
            Span::styled(format!("{}p", g.num_players), Style::default().fg(Color::DarkGray)),
            if g.illegal_moves > 0 {
                Span::styled(format!("  {}!", g.illegal_moves), Style::default().fg(Color::Red))
            } else {
                Span::raw("")
            },
        ]))
    }).collect();

    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title(" Recent Games "));
    f.render_widget(list, area);
}

fn draw_opponents(f: &mut ratatui::Frame, area: Rect, s: &SessionData) {
    let mut opponents: Vec<_> = s.known_opponents.iter().collect();
    opponents.sort_by(|a, b| b.1.games_seen.cmp(&a.1.games_seen));

    let items: Vec<ListItem> = opponents.iter().take(15).map(|(name, opp)| {
        let risk_color = if opp.estimated_risk > 0.6 { Color::Red } else if opp.estimated_risk > 0.3 { Color::Yellow } else { Color::Green };
        let short_name = if name.len() > 20 { &name[..20] } else { name };

        ListItem::new(Line::from(vec![
            Span::styled(format!(" {:<20}", short_name), Style::default().fg(Color::White)),
            Span::styled(format!("r:{:.1}", opp.estimated_risk), Style::default().fg(risk_color)),
            Span::raw("  "),
            Span::styled(format!("{}g", opp.games_seen), Style::default().fg(Color::DarkGray)),
            Span::raw("  "),
            Span::styled(format!("W:{} L:{}", opp.trades_won, opp.trades_lost), Style::default().fg(Color::DarkGray)),
        ]))
    }).collect();

    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title(" Known Opponents "));
    f.render_widget(list, area);
}
