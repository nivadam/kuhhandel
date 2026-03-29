import { useState, useEffect, useMemo } from 'react'
import { LineChart, Line, XAxis, YAxis, Tooltip, ResponsiveContainer, BarChart, Bar } from 'recharts'
import './App.css'

interface GameResult {
  timestamp: string
  ranking: [string, number][]
  our_place: number
  our_score: number
  illegal_moves: number
  num_players: number
  game_mode: string
}

interface KnownOpponent {
  estimated_risk: number
  counter_offer_rate: number
  games_seen: number
  trades_won: number
  trades_lost: number
  times_exposed: number
}

interface SessionData {
  bot_name: string
  created_at: string
  games: GameResult[]
  known_opponents: Record<string, KnownOpponent>
  aggression: number
}

interface SessionIndex {
  name: string
  games: number
  win_rate: number
  created_at: string
}

type ModeFilter = 'all' | 'server_bot_game' | 'pvp_games'

function App() {
  const [sessions, setSessions] = useState<SessionIndex[]>([])
  const [activeSession, setActiveSession] = useState<string>('default')
  const [session, setSession] = useState<SessionData | null>(null)
  const [filter, setFilter] = useState<ModeFilter>('all')

  // Load session index
  useEffect(() => {
    const fetchIndex = async () => {
      try {
        const res = await fetch('/sessions/index.json?' + Date.now())
        if (res.ok) setSessions(await res.json())
      } catch { /* ignore */ }
    }
    fetchIndex()
    const interval = setInterval(fetchIndex, 5000)
    return () => clearInterval(interval)
  }, [])

  // Load active session data
  useEffect(() => {
    const fetchSession = async () => {
      try {
        const res = await fetch(`/sessions/${activeSession}.json?` + Date.now())
        if (res.ok) setSession(await res.json())
      } catch { /* ignore */ }
    }
    fetchSession()
    const interval = setInterval(fetchSession, 3000)
    return () => clearInterval(interval)
  }, [activeSession])

  const games = useMemo(() => {
    if (!session) return []
    if (filter === 'all') return session.games
    return session.games.filter(g => g.game_mode === filter)
  }, [session, filter])

  if (!session) return <div className="empty">Loading... (run some games first)</div>

  const wins = games.filter(g => g.our_place === 1).length
  const winRate = games.length > 0 ? (wins / games.length * 100) : 0
  const top2 = games.filter(g => g.our_place <= 2).length
  const top2Rate = games.length > 0 ? (top2 / games.length * 100) : 0
  const avgScore = games.length > 0 ? games.reduce((s, g) => s + g.our_score, 0) / games.length : 0
  const totalIllegal = games.reduce((s, g) => s + g.illegal_moves, 0)

  const window = 3
  const chartData = games.map((g, i) => {
    const start = Math.max(0, i - window + 1)
    const slice = games.slice(start, i + 1)
    const wr = slice.filter(x => x.our_place === 1).length / slice.length * 100
    return { game: i + 1, winRate: Math.round(wr), score: g.our_score }
  })

  const opponents = Object.entries(session.known_opponents)
    .sort(([, a], [, b]) => b.games_seen - a.games_seen)

  const winColor = winRate >= 60 ? 'green' : winRate >= 40 ? 'yellow' : 'red'

  const hasPvp = session.games.some(g => g.game_mode === 'pvp_games')
  const hasTest = session.games.some(g => g.game_mode === 'server_bot_game')

  return (
    <>
      <div className="header">
        <h1>🐄 {session.bot_name}</h1>
        <div className="filters">
          {sessions.length > 1 && sessions.map(s => (
            <button
              key={s.name}
              className={activeSession === s.name ? 'active session-btn' : 'session-btn'}
              onClick={() => setActiveSession(s.name)}
            >
              {s.name} <span style={{ opacity: 0.5 }}>({s.games})</span>
            </button>
          ))}
          <span style={{ width: 1, background: '#2a2a3e', margin: '0 4px' }} />
          {(['all', ...(hasTest ? ['server_bot_game'] : []), ...(hasPvp ? ['pvp_games'] : [])] as ModeFilter[]).map(m => (
            <button key={m} className={filter === m ? 'active' : ''} onClick={() => setFilter(m)}>
              {m === 'all' ? 'All' : m === 'server_bot_game' ? 'Test' : 'PvP'}
            </button>
          ))}
        </div>
      </div>

      <div className="stats">
        <div className="stat-card">
          <div className="label">Games</div>
          <div className="value white">{games.length}</div>
        </div>
        <div className="stat-card">
          <div className="label">Win Rate</div>
          <div className={`value ${winColor}`}>{winRate.toFixed(0)}%</div>
        </div>
        <div className="stat-card">
          <div className="label">Top 2</div>
          <div className="value blue">{top2Rate.toFixed(0)}%</div>
        </div>
        <div className="stat-card">
          <div className="label">Avg Score</div>
          <div className="value white">{avgScore.toFixed(0)}</div>
        </div>
        <div className="stat-card">
          <div className="label">Aggression</div>
          <div className="value purple">{session.aggression.toFixed(2)}</div>
        </div>
        <div className="stat-card">
          <div className="label">Illegal</div>
          <div className={`value ${totalIllegal === 0 ? 'green' : 'red'}`}>{totalIllegal}</div>
        </div>
      </div>

      {games.length > 1 && (
        <div className="chart-section">
          <h2>Win Rate Trend (rolling {window})</h2>
          <ResponsiveContainer width="100%" height={180}>
            <LineChart data={chartData}>
              <XAxis dataKey="game" stroke="#333" fontSize={11} />
              <YAxis domain={[0, 100]} stroke="#333" fontSize={11} tickFormatter={v => `${v}%`} />
              <Tooltip
                contentStyle={{ background: '#1a1a2e', border: '1px solid #2a2a3e', borderRadius: 6, fontSize: 12 }}
                formatter={(v: number) => [`${v}%`, 'Win Rate']}
              />
              <Line type="monotone" dataKey="winRate" stroke="#60a5fa" strokeWidth={2} dot={false} />
            </LineChart>
          </ResponsiveContainer>
        </div>
      )}

      {games.length > 1 && (
        <div className="chart-section">
          <h2>Score per Game</h2>
          <ResponsiveContainer width="100%" height={140}>
            <BarChart data={chartData}>
              <XAxis dataKey="game" stroke="#333" fontSize={11} />
              <YAxis stroke="#333" fontSize={11} />
              <Tooltip
                contentStyle={{ background: '#1a1a2e', border: '1px solid #2a2a3e', borderRadius: 6, fontSize: 12 }}
              />
              <Bar dataKey="score" fill="#4ade80" radius={[2, 2, 0, 0]} />
            </BarChart>
          </ResponsiveContainer>
        </div>
      )}

      <div className="columns">
        <div className="panel">
          <h2>Recent Games</h2>
          {games.length === 0 && <div className="empty">No games yet</div>}
          {[...games].reverse().slice(0, 30).map((g, i) => {
            const num = games.length - i
            const medal = g.our_place === 1 ? 'win' : g.our_place === 2 ? 'second' : 'other'
            const medalText = g.our_place === 1 ? 'W' : `${g.our_place}`
            const isPvp = g.game_mode === 'pvp_games'
            return (
              <div className="game-row" key={i}>
                <span className="game-num">#{num}</span>
                <span className={`medal ${medal}`}>{medalText}</span>
                <span className="score">{g.our_score}</span>
                <span className="players">{g.num_players}p</span>
                <span className={`mode-tag ${isPvp ? 'pvp' : ''}`}>{isPvp ? 'pvp' : 'test'}</span>
                {g.illegal_moves > 0 && <span style={{ color: '#f87171', fontSize: 11 }}>{g.illegal_moves}!</span>}
              </div>
            )
          })}
        </div>

        <div className="panel">
          <h2>Known Opponents ({opponents.length})</h2>
          {opponents.length === 0 && <div className="empty">No opponents yet</div>}
          {opponents.slice(0, 20).map(([name, opp]) => {
            const riskColor = opp.estimated_risk > 0.6 ? '#f87171' : opp.estimated_risk > 0.3 ? '#facc15' : '#4ade80'
            return (
              <div className="opp-row" key={name}>
                <span className="opp-name">{name.length > 25 ? name.slice(0, 25) + '…' : name}</span>
                <span className="opp-risk" style={{ color: riskColor }}>{opp.estimated_risk.toFixed(2)}</span>
                <span className="opp-games">{opp.games_seen}g</span>
              </div>
            )
          })}
        </div>
      </div>

      <div className="refresh-note">Auto-refresh 3s · Session: {activeSession}</div>
    </>
  )
}

export default App
