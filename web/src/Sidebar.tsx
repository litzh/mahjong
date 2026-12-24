import { useEffect, useRef, useState } from 'react'
import {
  Bot,
  Trophy,
  ChartNoAxesColumn,
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  Dices,
  History,
  List,
  MousePointerClick,
  RotateCcw,
  SlidersHorizontal,
} from 'lucide-react'
import { changes } from './Rules'
import { Advice } from './Advice'
import { Tile } from './Art'
import {
  type Analysis,
  type GameEvent,
  type Evaluation,
  type Judgment,
  type Table,
  api,
  handFor,
  names,
  seatStrategy,
  seats,
  strategySummary,
  tileName,
  wind,
} from './model'

function Seed({ t }: { t: Table }) {
  const [copied, set] = useState(false)
  const { seed, bot_seed } = t.session.config
  async function copy() {
    try {
      await navigator.clipboard.writeText(seed)
      set(true)
      setTimeout(() => set(false), 1300)
    } catch {
      window.prompt('复制牌墙种子', seed)
    }
  }
  return (
    <div className="seed">
      <span>牌墙种子</span>
      <code title={seed + '\n机器人种子 ' + bot_seed}>{seed}</code>
      <button className="icon" aria-label="复制牌墙种子" title="复制牌墙种子" onClick={copy}>
        {copied ? <Check /> : <Copy />}
      </button>
    </div>
  )
}
function Information({ t, restart, showRules, showStandings }: Pick<Props, 't' | 'showRules' | 'showStandings'> & { restart: () => void }) {
  const count = changes(t)
  const p = t.position
  return (
    <section className="panel info">
      <div className="row">
        <h2>第 {t.session.round} 副</h2>
        <span
          className="policy"
          title={seats.filter((s) => s !== t.session.config.human)
            .map((s) => wind(s) + '家 · ' + seatStrategy(t, s)).join('\n')}
        >
          <Bot />
          {strategySummary(t.session)}
        </span>
        <button
          className={count ? 'icon custom-rules' : 'icon'}
          aria-label="本副规则"
          title={count ? '本副规则，已改 ' + count + ' 项' : '本副规则'}
          onClick={showRules}
        >
          <SlidersHorizontal />
        </button>
        <button className="icon" title="相同种子重开，保留原牌谱" aria-label="同种重开" onClick={restart}>
          <RotateCcw />
        </button>
      </div>
      {t.competition && (
        <button className="wind-progress" onClick={showStandings} aria-label="比赛积分榜">
          <Trophy size={15} />
          {t.competition.finished ? '一风赛已结束' : '第 ' + t.competition.circle + ' 圈 · 第 ' + t.competition.dealer_turn + ' 庄'}
          {t.competition.repeats > 0 && !t.competition.finished && ' · 连庄 ' + t.competition.repeats}
          <span>积分榜 ›</span>
        </button>
      )}
      <div className="mapping">
        <div>
          指示牌
          <span>
            <Tile code={p.indicator} />
          </span>
        </div>
        <div>
          皮子
          <span>
            {p.pi.map((c, i) => (
              <Tile key={i} code={c} />
            ))}
          </span>
        </div>
        <div>
          癞子
          <span>
            <Tile code={p.lai} />
          </span>
        </div>
      </div>
      <Seed t={t} />
    </section>
  )
}
const descriptions: Record<string, string> = {
  indicator: '翻开指示牌',
  discard: '打出',
  draw: '摸牌',
  jia_gang_pending: '申请加杠',
  ended: '本副结束',
}
function eventLine(e: GameEvent, t: Table) {
  if (e.type === 'started')
    return (
      <>
        {wind(e.dealer!)}家坐庄{' '}
        <span className="dice">
          <Dices size={17} />
          {e.dice?.join(' + ')}
        </span>
      </>
    )
  if (e.entry) return wind(e.entry.seat) + '家' + names[e.entry.kind] + (e.entry.jin_ding ? ' · 金顶' : '')
  if (e.type === 'ended' && t.outcome)
    return t.outcome.winner ? wind(t.outcome.winner) + '家和牌 · ' + names[t.outcome.source!.type] : '荒庄'
  const tile = e.tile ?? e.indicator ?? e.meld?.take ?? e.meld?.tiles?.[0]
  const msg =
    e.type === 'dan_gang'
      ? e.replace
        ? '杠并补牌'
        : '打出不补'
      : e.source === 'replacement'
        ? '补牌'
        : e.meld
          ? names[e.meld.type]
          : descriptions[e.type]
  return (
    <>
      {e.seat && (
        <b className={e.seat === t.session.config.human ? 'you' : ''}>
          {wind(e.seat)}
          {e.seat === t.session.config.human ? ' · 我' : '家'}
        </b>
      )}
      {msg}
      {tile && (
        <>
          <Tile code={tile} />
          {tileName(tile)}
        </>
      )}
    </>
  )
}
function Log({ t, jump }: { t: Table; jump: (at: number) => void }) {
  const el = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (el.current) el.current.scrollTop = el.current.scrollHeight
  }, [t])
  return (
    <div className="scroll log" ref={el}>
      {t.events.map(
        (e, i) =>
          e.type !== 'window_closed' && (
            <button key={i} title="查看此步" onClick={() => jump(e.rev)}>
              <code>{String(e.rev).padStart(2, '0')}</code>
              {eventLine(e, t)}
              <ChevronRight size={14} />
            </button>
          ),
      )}
      {t.rev === 0 && <div className="waiting">红中始终是皮子</div>}
    </div>
  )
}

function verdict(j: Judgment) {
  if (j.can_hu) {
    const fan = seats.filter((s) => j.fan_by_seat?.[s] != null).map((s) => wind(s) + j.fan_by_seat![s] + '番')
    return ['可和牌', ...fan].join(' ')
  }
  if (j.can_hu === null) return '信息不足'
  return (
    j.reasons
      ?.map((r) =>
        r.code === 'INSUFFICIENT_FAN' && r.seat
          ? wind(r.seat) + '家仅 ' + r.fan + ' 番'
          : (names[r.code] ?? r.code),
      )
      .join('、') || '不能和牌'
  )
}
// 只复用同一步的结果，避免翻页时根据上一步的候选发起模拟。
function useStudyResult<T>(t: Table, op: 'analyze' | 'advice_l4' | 'advice_l5', enabled = true, version?: 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9) {
  const [saved, save] = useState<{ table: Table; result?: T; error?: string }>()
  const current = saved?.table === t ? saved : undefined
  useEffect(() => {
    if (!enabled || current) return
    let active = true
    api<T>(op, { id: t.game_id, at: t.rev, version })
      .then((result) => {
        if (active) save({ table: t, result })
      })
      .catch((e) => {
        if (active) save({ table: t, error: e.message })
      })
    return () => { active = false }
  }, [t, op, enabled, current, version])
  return current
}

function Study({ t, selected }: { t: Table; selected: number }) {
  const [level, setLevel] = useState<2 | 3 | 4 | 5>(2)
  const { result: data, error } = useStudyResult<Analysis | null>(t, 'analyze') ?? {}
  const needL4 = level === 4 && !!data?.advice_l3
  const [version, setVersion] = useState<4 | 5 | 6 | 7 | 8 | 9>(4)
  const unified = useStudyResult<Evaluation>(t, 'advice_l4', needL4 && version === 4, 4)
  const estimated = useStudyResult<Evaluation>(t, 'advice_l4', needL4 && version === 5, 5)
  const calibrated = useStudyResult<Evaluation>(t, 'advice_l4', needL4 && version === 6, 6)
  const stable = useStudyResult<Evaluation>(t, 'advice_l4', needL4 && version === 7, 7)
  const retrained = useStudyResult<Evaluation>(t, 'advice_l4', needL4 && version === 8, 8)
  const defense = useStudyResult<Evaluation>(t, 'advice_l4', needL4 && version === 9, 9)
  const needL5 = level === 5 && !!data?.advice_l3
  const [model, setModel] = useState<1 | 2 | 3 | 4 | 5>(1)
  const habits = useStudyResult<Evaluation>(t, 'advice_l5', needL5 && model === 1, 1)
  const estimatedStyle = useStudyResult<Evaluation>(t, 'advice_l5', needL5 && model === 2, 2)
  const wuhan = useStudyResult<Evaluation>(t, 'advice_l5', needL5 && model === 3, 3)
  const big = useStudyResult<Evaluation>(t, 'advice_l5', needL5 && model === 4, 4)
  const efficiency = useStudyResult<Evaluation>(t, 'advice_l5', needL5 && model === 5, 5)
  const personal = { 1: habits, 2: estimatedStyle, 3: wuhan, 4: big, 5: efficiency }[model]
  const current = needL5 ? personal : { 4: unified, 5: estimated, 6: calibrated, 7: stable, 8: retrained, 9: defense }[version]
  const code = handFor(t)[selected]
  const opts = data?.options
  const waits = opts?.find((o) => o.action.tile === code)?.waits ?? data?.waits
  return (
    <div className="scroll study">
      <h3>
        公开番数 <small>不含庄家、硬和和来牌</small>
      </h3>
      <div className="public">
        {seats.map((s) => (
          <div key={s}>
            {wind(s)} <b>{t.fixed[s]} 番</b>
          </div>
        ))}
      </div>
      {error ? (
        <p>{error}</p>
      ) : data === undefined ? (
        <p>计算中…</p>
      ) : data === null ? (
        <p>可回到任意行牌步骤查看分析。</p>
      ) : (
        <>
          {!t.m13_mode && <>
          {data.advice_l3 && (
            <div className="advice-level" role="group" aria-label="建议等级">
              <button aria-pressed={level === 2} onClick={() => setLevel(2)}>L2 初级</button>
              <button aria-pressed={level === 3} onClick={() => setLevel(3)}>L3 中级</button>
              <button aria-pressed={level === 4} onClick={() => setLevel(4)}>L4 高级</button>
              <button aria-pressed={level === 5} onClick={() => setLevel(5)}>L5 建模</button>
            </div>
          )}
          {needL4 && (
            <div className="advice-level rollout-level" role="group" aria-label="模拟对手">
              <button aria-pressed={version === 4} onClick={() => setVersion(4)}>统一攻防</button>
              <button aria-pressed={version === 5} onClick={() => setVersion(5)} title="按本副牌河估计">分家 v5</button>
              <button aria-pressed={version === 6} onClick={() => setVersion(6)} title="结合弃牌、副露和本风历史估计">分家 v6</button>
              <button aria-pressed={version === 7} onClick={() => setVersion(7)} title="分批复核净分和名次，检查强手风险">稳定 v7</button>
              <button aria-pressed={version === 8} onClick={() => setVersion(8)} title="在 v7 基础上按全求人新规则重训对手识别和模拟打法">重训 v8</button>
              <button aria-pressed={version === 9} onClick={() => setVersion(9)} title="逐张评估即时点炮损失，兼顾活听和本副收益">攻防 v9</button>
            </div>
          )}
          {needL5 && (
            <div className="advice-level personal-level" role="group" aria-label="L5 策略">
              <button aria-pressed={model === 1} onClick={() => setModel(1)}>个人打法 v1</button>
              <button aria-pressed={model === 2} onClick={() => setModel(2)}>风格估计 v2</button>
              <button aria-pressed={model === 3} onClick={() => setModel(3)}>武汉策略 v3</button>
              <button aria-pressed={model === 4} onClick={() => setModel(4)}>大和路线 v4</button>
              <button aria-pressed={model === 5} onClick={() => setModel(5)}>牌效分析 v5</button>
            </div>
          )}
          {(needL4 || needL5) && !current ? <p role="status">正在模拟候选动作…</p>
            : level >= 4 && current?.error ? <p role="alert">{current.error}</p>
            : <Advice key={[t.game_id, t.rev, selected, level, version, model].join('-')}
                data={{ ...data, advice_l4: needL4 ? current?.result : undefined, advice_l5: personal?.result }} code={code} level={level} />}
          </>}
          {data.current && <p>当前来牌 · {verdict(data.current)}</p>}
          {(waits || opts) && (
            <>
              <h3>{opts && code ? '打出 ' + tileName(code) + ' 后' : '听牌分析'}</h3>
              {waits ? (
                waits.length ? (
                  waits.map((w) => (
                    <div className="wait" key={w.tile}>
                      <Tile code={w.tile} />
                      <b>未见 {w.unseen}</b>
                      <span>
                        {w.by_source.map((j) => (
                          <span
                            key={j.source.from ?? 'self'}
                            title={verdict(j)}
                            className={j.can_hu ? 'ok' : ''}
                          >
                            {j.source.from ? wind(j.source.from) : '摸'}
                          </span>
                        ))}
                      </span>
                    </div>
                  ))
                ) : (
                  <p>暂无成牌组合</p>
                )
              ) : (
                <p>选一张手牌查看打出后的听牌情况。</p>
              )}
              {!!waits?.length && <p>绿色为可和来源，悬停查看原因。</p>}
            </>
          )}
          <h3>
            未见牌 <small>含他家暗牌</small>
          </h3>
          {['w', 'b', 't', 'z'].map((suit) => (
            <div className="counts" key={suit}>
              {Array.from({ length: suit === 'z' ? 7 : 9 }, (_, i) => {
                const c = i + 1 + suit
                return (
                  <div key={c} className={data.counts[c].unseen ? '' : 'zero'}>
                    <Tile code={c} />
                    {data.counts[c].unseen}
                  </div>
                )
              })}
            </div>
          ))}
        </>
      )}
    </div>
  )
}

type Props = {
  t: Table
  live: Table
  selected: number
  reviewing: boolean
  full: boolean
  loading: boolean
  at: number
  jump: (at: number, full?: boolean) => void
  exit: () => void
  showRules: () => void
  showStandings: () => void
  branch: (at: number) => void
}
export function Sidebar({
  t,
  live,
  selected,
  reviewing,
  full,
  loading,
  jump,
  exit,
  branch,
  at,
  showRules,
  showStandings,
}: Props) {
  const [study, setStudy] = useState(false)
  return (
    <aside>
      <Information t={t} showRules={showRules} showStandings={showStandings} restart={() => branch(0)} />
      {reviewing && (
        <section className="panel review">
          <div className="row">
            <h2>复盘</h2>
            {live.outcome && (
              <label>
                <input type="checkbox" checked={full} onChange={() => jump(t.rev, !full)} />
                全知视角
              </label>
            )}
            <button onClick={exit}>返回牌桌</button>
          </div>
          <div className="row">
            <button
              className="icon"
              title="上一步"
              disabled={!t.rev || loading}
              onClick={() => jump(t.rev - 1)}
            >
              <ChevronLeft />
            </button>
            <input
              type="range"
              aria-label="复盘进度"
              min={0}
              max={live.rev}
              value={at}
              onChange={(e) => jump(+e.target.value)}
            />
            <button
              className="icon"
              title="下一步"
              disabled={t.rev >= live.rev || loading}
              onClick={() => jump(t.rev + 1)}
            >
              <ChevronRight />
            </button>
            <code>
              {at}/{live.rev}
            </code>
          </div>
          <button className="soft" disabled={loading || !!t.outcome} onClick={() => branch(t.rev)}>
            从这里改打
          </button>
        </section>
      )}
      <section className="panel activity">
        <div className="tabs">
          <button className={!study ? 'chosen' : ''} onClick={() => setStudy(false)}>
            <List />
            牌局记录
          </button>
          <button className={study ? 'chosen' : ''} onClick={() => setStudy(true)}>
            <ChartNoAxesColumn />
            算牌辅助
          </button>
        </div>
        {study ? <Study t={t} selected={selected} /> : <Log t={t} jump={jump} />}
        {!reviewing && (
          <footer>
            <MousePointerClick size={16} />
            {study ? '仅按本人可见信息分析' : '单击选牌，再次点击打出'}
            <button disabled={!live.rev} onClick={() => jump(live.rev)}>
              <History />
              复盘
            </button>
          </footer>
        )}
      </section>
    </aside>
  )
}
