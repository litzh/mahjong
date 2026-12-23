import { type CSSProperties } from 'react'
import { ChevronDown, Coins, TriangleAlert } from 'lucide-react'
import { Mascot, Tile } from './Art'
import {
  type Action,
  type Seat,
  type Table,
  handFor,
  label,
  names,
  order,
  player,
  score,
  seatStrategy,
  tileName,
  wind,
} from './model'

type Props = {
  t: Table
  selected: number
  select: (i: number) => void
  step: (action: Action) => void
  paused: boolean
  reviewing: boolean
  busy: boolean
  result: () => void
}
const positions = ['self', 'right', 'across', 'left']

function Compass({ t, active }: { t: Table; active?: Seat }) {
  const p = t.position
  return (
    <div className="compass">
      <svg viewBox="-100 -100 200 200" className="dial" aria-hidden="true">
        <circle r="96" stroke="#caa560" strokeWidth="1.2" />
        <circle r="90" stroke="#a68954" strokeWidth=".7" />
        <circle r="60" stroke="#928259" strokeWidth="1" />
        <circle r="56" stroke="#928259" strokeWidth=".5" />
        {Array.from({ length: 48 }, (_, i) => (
          <path key={i} transform={'rotate(' + 7.5 * i + ')'} d="M0 91V87" stroke="#c3ab70" />
        ))}
        {order(t.session.config.human).map((s, i) => (
          <g key={s} transform={'rotate(' + -90 * i + ')'}>
            <path
              d="M-50 84Q0 114 50 84"
              stroke={s === active ? '#ffcf6c' : '#857853'}
              strokeWidth={s === active ? 5 : 1}
              strokeLinecap="round"
            />
            <path d="M-3 69L0 63L3 69L0 75Z" fill="#c6a05e" transform="rotate(45)" />
          </g>
        ))}
      </svg>
      {order(t.session.config.human).map((s, i) => (
        <span key={s} className={positions[i] + (active === s ? ' lit' : '')}>
          {wind(s)}
        </span>
      ))}
      <strong>{p.wall_left}</strong>
      <small>剩余牌</small>
    </div>
  )
}

function SeatInfo({ t, s, idx, active }: { t: Table; s: Seat; idx: number; active: boolean }) {
  const h = t.session.config.human,
    p = t.position
  return (
    <div
      className={'seat ' + positions[idx] + (active ? ' active' : '')}
      title={
        wind(s) +
        '家 · ' +
        seatStrategy(t, s) +
        ' · ' +
        p.hand_sizes[s] +
        ' 张手牌 · ' +
        p.open_meld_count[s] +
        ' 口 · 公开 ' +
        t.fixed[s] +
        ' 番'
      }
    >
      <Mascot idx={idx} />
      <div className="player">
        <div>
          <b>{wind(s)}</b>
          {player(s, h)}
          {s === p.dealer && <i>庄</i>}
        </div>
        <span>
          <Coins />
          {score(t, s)}
        </span>
      </div>
      {p.open_meld_count[s] > 0 && <small>{p.open_meld_count[s]} 口</small>}
    </div>
  )
}

function Opponent({ t, s, idx }: { t: Table; s: Seat; idx: number }) {
  const p = t.position
  const hand = Array.from({ length: p.hand_sizes[s] }, (_, i) => t.hands?.[s][i])
  const drawn = !t.hands && p.actor === s && t.events.at(-1)?.type === 'draw'
  const count = hand.length + p.melds[s].reduce((n, m) => n + (m.tiles?.length ?? 4) + 0.4, 0)
  return (
    <div className={'rack ' + positions[idx]} style={{ '--ratio': Math.min(1, 14 / count) } as CSSProperties}>
      {hand.map((c, i) => (
        <Tile key={i} code={c} extra={drawn && i === hand.length - 1 ? 'drawn' : ''} />
      ))}
      <Melds t={t} s={s} />
    </div>
  )
}
function Melds({ t, s }: { t: Table; s: Seat }) {
  return (
    <>
      {t.position.melds[s].map((m, i) => (
        <span
          className="meld"
          key={i}
          title={names[m.type] + (m.from ? ' · 来自' + wind(m.from) + '家' : '')}
        >
          {(m.tiles ?? [undefined, undefined, undefined, undefined]).map((tile, j) => (
            <Tile code={tile} key={j} extra={tile && m.type === 'an_gang' ? 'concealed' : ''} />
          ))}
        </span>
      ))}
    </>
  )
}
function Singles({ t, s, idx }: { t: Table; s: Seat; idx: number }) {
  return (
    <div className={'singles ' + positions[idx]}>
      {t.position.singles[s].map((code, j) => (
        <Tile key={j} code={code} />
      ))}
    </div>
  )
}
function River({ t, s, idx }: { t: Table; s: Seat; idx: number }) {
  const p = t.position
  const tiles = p.rivers[s].slice()
  const pending = p.pending?.from === s
  if (pending) tiles.push(p.pending!.tile)
  const last = t.events.findLast((e) => ['discard', 'meld', 'dan_gang'].includes(e.type))
  const latest = pending || (!p.pending && last?.type === 'discard' && last.seat === s)
  const factor = Math.min(1, (idx === 0 ? 2.54 : 3.7) / Math.ceil(tiles.length / 6))
  return (
    <div className={'river ' + positions[idx]} style={{ '--ratio': factor } as CSSProperties}>
      {tiles.map((code, i) => (
        <span className={latest && i === tiles.length - 1 ? 'latest' : ''} key={i}>
          <Tile code={code} />
          {pending && i === tiles.length - 1 && <ChevronDown />}
        </span>
      ))}
    </div>
  )
}
function Actions({ t, selected, step, paused, reviewing, busy, result }: Props) {
  const p = t.position
  const code = handFor(t)[selected]
  const actions = t.legal_actions.filter(
    (a) => (a.type !== 'dan_gang' && a.type !== 'discard') || a.tile === code,
  )
  const message = () => {
    if (reviewing) return '复盘 · 第 ' + t.rev + ' 步'
    if (!t.needs_input) return paused ? '已暂停' : p.actor ? wind(p.actor) + '家行牌中' : '等待响应'
    if (p.pending)
      return (
        wind(p.pending.from) + '家' + (p.phase === 'rob' ? '加杠' : '打出') + ' ' + tileName(p.pending.tile)
      )
    if (p.phase === 'hai_di') return '海底'
    if (code) return ''
    return '轮到你出牌'
  }
  const stopped = p.tui_jin_missed && p.rules.tui_jin_stop_hu
  const caution = [
    t.duties.withheld ? (p.rules.tui_jin_repair ? '漏推 · 尚可补救' : '漏推 · 本副承包') : '',
    t.duties.push ? '推金 · 尽量杠出皮子' : '',
    ...t.duties.rain.map((i) => '下雨 · ' + '万筒条'[i]),
    ...t.duties.rain_exempt.map((s) => '按要求下雨，对' + wind(s) + '家免全求人承包'),
    p.wall_left === 13 ? '本轮不能补牌' : '',
  ].filter(Boolean)
  const blockedTiles = typeof p.guo_shui === 'object' ? p.guo_shui : {}
  const tileLimit = (tile: string) =>
    tileName(tile) + (blockedTiles[tile] === 'blocked' ? '禁和点炮' : '须金顶')
  const limits = Object.keys(blockedTiles).map(tileLimit)
  function limitText() {
    if (stopped) return '已漏推 · 本副停和'
    if (t.peng_peng_all_wait) return '见字和 · 仅自摸或抢杠'
    if (p.guo_shui === 'blocked') return '已过水 · 暂不能和点炮'
    if (p.guo_shui === 'jin_ding_only') return '已过水 · 点炮须金顶'
    if (!limits.length) return ''
    if (p.pending && blockedTiles[p.pending.tile] && p.phase === 'claim')
      return '过水 · ' + tileLimit(p.pending.tile)
    return '过水 · ' + (limits.length > 2 ? limits.length + ' 种牌受限' : limits.join('、'))
  }
  const limit = limitText()
  return (
    <div className="controls" aria-live="polite">
      {t.outcome && !reviewing ? (
        <button className="gold" onClick={result}>
          查看结算
        </button>
      ) : (
        <>
          {limit && !t.outcome && (
            <small
              className="hu-limit"
              title={
                stopped
                  ? '本副不能自摸、接炮或抢杠，补推后也不恢复。'
                  : t.peng_peng_all_wait
                  ? '四组刻或杠之外能留一张癞子单钓，不能和普通点炮。'
                  : [...limits, '本人摸牌、补牌或吃碰生效后解除。抢杠不受限制。'].join('。')
              }
            >
              <TriangleAlert size={14} />
              {limit}
            </small>
          )}
          {caution.length > 0 && p.phase === 'turn' && t.needs_input && !reviewing && (
            <small className={t.duties.rain_exempt.length ? 'rain-duty' : undefined}>
              <TriangleAlert size={14} />
              {caution.join('　')}
            </small>
          )}
          {message() && <div className={'cue ' + (t.needs_input ? 'turn' : '')}>{message()}</div>}
          {!reviewing &&
            t.needs_input &&
            actions.map((a, i) => (
              <button
                key={a.type + i}
                disabled={busy}
                className={a.type === 'pass' || a.replace === false ? 'pass' : 'gold'}
                onClick={() => step(a)}
                data-action={a.type}
              >
                {label(a)}{' '}
                {a.use?.map((c) => (
                  <Tile key={c} code={c} />
                ))}
                {a.tile && a.type !== 'dan_gang' && <Tile code={a.tile} />}
              </button>
            ))}
        </>
      )}
    </div>
  )
}

export function Board(props: Props) {
  const { t, select, selected, step, busy, reviewing } = props
  const h = t.session.config.human,
    p = t.position,
    hand = handFor(t)
  const active = t.needs_input ? h : (p.actor ?? p.pending?.from)
  const clickable = !busy && !reviewing && t.needs_input && p.phase === 'turn'
  return (
    <section
      className="board"
      aria-label="牌桌"
      onClick={(e) => {
        if (!(e.target as Element).closest('button')) select(-1)
      }}
    >
      <div className="surface">
        {[0, 1, 2, 3].map((i) => (
          <svg
            key={i}
            className={'corner c' + i}
            viewBox="0 0 80 80"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.6"
          >
            <path d="M2 78V2H78M9 52V31H20V20H31V9H52M9 21V9H21M14 14H25V4M14 14V25H4M33 15H65M15 33V65" />
          </svg>
        ))}
        <div className="seal" aria-hidden="true">
          <svg viewBox="-180 -180 360 360" fill="none" stroke="currentColor" strokeWidth=".7">
            {[121, 127, 160, 164].map((r) => (
              <circle r={r} key={r} />
            ))}
            {Array.from({ length: 24 }, (_, i) => (
              <g transform={'rotate(' + i * 15 + ')'} key={i}>
                <path d="M0 127C4 142 20 146 0 160C-20 146-4 142 0 127ZM0 138L4 148L0 154L-4 148Z" />
                <path d="M0 128Q20 151 21 158Q20 122 31 125" />
              </g>
            ))}
          </svg>
        </div>
        <Compass t={t} active={active} />
        {order(h).map((s, i) => (
          <div key={s}>
            <SeatInfo s={s} t={t} idx={i} active={active === s} />
            {i !== 0 && <Opponent t={t} s={s} idx={i} />}
            <River s={s} t={t} idx={i} />
            <Singles s={s} t={t} idx={i} />
          </div>
        ))}
        <Actions {...props} />
        <div
          className="rack self"
          style={
            {
              '--ratio': Math.min(
                1,
                14.5 /
                  (hand.length + 0.76 * p.melds[h].reduce((n, m) => n + (m.tiles?.length ?? 4) + 0.5, 0)),
              ),
            } as CSSProperties
          }
        >
          {hand.map((code, i) => {
            const marked = selected === i
            const discard = t.legal_actions.find((a) => a.type === 'discard' && code === a.tile)
            return (
              <button
                type="button"
                key={i}
                className={(marked ? 'selected ' : '') + (p.drawn && i === hand.length - 1 ? 'drawn' : '')}
                disabled={!clickable && !(reviewing && p.actor === h && p.phase === 'turn')}
                aria-pressed={marked}
                aria-label={tileName(code)}
                data-tile={code}
                onClick={() => (!reviewing && marked && discard ? step(discard) : select(marked ? -1 : i))}
              >
                <Tile code={code} tag={p.lai === code ? '癞' : p.pi.includes(code) ? '皮' : undefined} />
              </button>
            )
          })}
          <Melds s={h} t={t} />
        </div>
      </div>
    </section>
  )
}
