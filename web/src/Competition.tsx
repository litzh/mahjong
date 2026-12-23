import { Trophy } from 'lucide-react'
import { type Table, type HandResult, player, points, seats, wind } from './model'
import { Mascot } from './Art'

export function CompetitionSummary({ t }: { t: Table }) {
  const c = t.competition!
  const first = c.standings.filter((r) => r.rank === 1)
  const heading = c.finished
    ? first.map((r) => wind(r.seat) + '家').join('、') + (first.length > 1 ? ' 并列第一' : ' 获胜')
    : '第 ' + c.circle + ' 圈 · 第 ' + c.dealer_turn + ' 庄' + (c.repeats ? ' · 连庄 ' + c.repeats : '')
  return (
    <div className="wind-summary">
      <div className="row">
        <strong><Trophy size={16} />{heading}</strong>
        <span>{c.finished ? '共 ' + t.session.round + ' 副' : '已交庄 ' + c.rotations + ' / ' + c.total_rotations}</span>
      </div>
      <div className="wind-track" aria-hidden="true">
        {Array.from({ length: c.total_rotations }, (_, i) =>
          <span key={i} className={i < c.rotations ? 'done' : i === c.rotations ? 'current' : ''} />)}
      </div>
      <small>{t.position.rules.dealer_continues ? '庄家和牌连庄' : '每副轮庄'} · 允许负分 · 同分并列</small>
    </div>
  )
}

export function Scorecard({ t }: { t: Table }) {
  const hands: HandResult[] = [...(t.session.history ?? [])]
  if (t.outcome) hands.push({
    dealer: t.position.dealer, winner: t.outcome.winner,
    jin_ding: t.outcome.previous_jin_ding != null, delta: t.outcome.delta,
  })
  if (!hands.length) return <p>首副结束后显示每家的净分。</p>
  return (
    <div className="scorecard">
      <table aria-label="逐副积分">
        <thead><tr><th>副</th><th>庄</th><th>结果</th>{seats.map((s) =>
          <th key={s}>{wind(s)}{s === t.session.config.human && ' · 我'}</th>)}</tr></thead>
        <tbody>{hands.map((hand, i) => {
          const prev = hands[i - 1]
          const gold = !hand.jin_ding ? '和' : !prev?.jin_ding ? '金顶' : prev.winner === hand.winner ? '连金' : '反金'
          return (
            <tr key={i}>
              <td>{i + 1}</td>
              <td>{wind(hand.dealer)}{prev?.dealer === hand.dealer && '连'}</td>
              <td>{hand.winner ? wind(hand.winner) + gold : '荒庄'}</td>
              {seats.map((s) => <td key={s} className={hand.delta[s].num > 0 ? 'gain' : ''}>{points(hand.delta[s], true)}</td>)}
            </tr>
          )
        })}</tbody>
      </table>
    </div>
  )
}

export function Standings({ t }: { t: Table }) {
  const h = t.session.config.human
  return (
    <div className="standings">
      <CompetitionSummary t={t} />
      {t.competition!.standings.map(({ seat, rank, net }) => (
        <div className="row total" key={seat}>
          <strong className="placement">{rank}</strong>
          <Mascot idx={(4 + seats.indexOf(seat) - seats.indexOf(h)) % 4} />
          {wind(seat)} · {player(seat, h)}
          <b className={net.num > 0 ? 'positive' : ''}>{points(net, true)}</b>
        </div>
      ))}
      <h3>逐副积分</h3>
      <Scorecard t={t} />
      {!t.outcome && <small>总分包含本副已结算的七皮、十杠。逐副明细只列出已结束的牌局。</small>}
    </div>
  )
}
