import { useEffect, useRef, useState, type ReactNode } from 'react'
import { ArrowRight, Brain, Check, ChevronRight, Dices, Download, History, Upload, X } from 'lucide-react'
import {
  type Config,
  type Entry,
  type BySeat,
  type Budget,
  type Perception,
  type Players,
  type Policy,
  type Seat,
  type Style,
  styleNames,
  type Table,
  api,
  defaults,
  levels,
  memoryName,
  names,
  player,
  policyName,
  rolloutNames,
  points,
  score,
  samePerception,
  seatPolicy,
  seats,
  strategySummary,
  tileName,
  wind,
} from './model'
import { CompetitionSummary, Scorecard } from './Competition'
import { Mascot, Tile } from './Art'

import { RuleButton, RuleSettings, newRules } from './Rules'
import { PerceptionSettings } from './Perception'

export type ModalKind = 'rules' | 'new' | 'files' | 'result' | 'standings' | null
export type Recent = { id: string; at: number; config: Config; players?: Players; round: number; rev: number; ended: boolean }
type Run = (op: string, params: object) => void
const strategies = Object.keys(levels) as Policy[]
const descriptions: Record<Policy, string> = {
  uniform: '等概率选动作，可能过和。',
  basic: '补皮留癞，兼顾推金与下雨。',
  heuristic: '比较向听和进张，考虑开口与补牌。',
  intermediate: '比较做牌收益，防点炮和承包。',
  monte_carlo: '模拟多种出法，比较净分与名次。',
  personalized: '根据各家吃碰、弃牌习惯调整模拟。',
}
export function Modal({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    ref.current?.showModal()
  }, [])
  return (
    <dialog
      ref={ref}
      onCancel={close}
      onClick={(e) => {
        if (e.target === ref.current) close()
      }}
    >
      <div className="dialog">
        <div className="row">
          <h2>{title}</h2>
          <button className="icon" title="关闭" onClick={close}>
            <X />
          </button>
        </div>
        {children}
      </div>
    </dialog>
  )
}
export function Setup({ t, run }: { t: Table; run: Run }) {
  const [cfg, set] = useState({
    ...defaults,
    ...t.session.config,
    rules: newRules(t),
    seed: '',
    bot_seed: '',
  })
  const [editing, edit] = useState<'rules' | 'memory' | null>(null)
  const presets = t.perception_presets
  const [memory, setMemory] = useState<BySeat<Perception>>(() =>
    Object.fromEntries(seats.map((s) => {
      const p = t.session.players[s]
      return [s, (p.type === 'ai' && p.perception) || presets[4]]
    })) as BySeat<Perception>,
  )
  type Simulation = { version: number; budget: Budget }
  const [simulations, setSimulations] = useState<BySeat<Simulation>>(() =>
    Object.fromEntries(seats.map((s) => {
      const p = t.session.players[s]
      return [s, p.type === 'ai' && p.budget
        ? { version: p.level === 5 ? 4 : p.version, budget: p.budget }
        : { version: 4, budget: { samples: 8, candidates: 3, max_steps: 256 } }]
    })) as BySeat<Simulation>,
  )
  const [styles, setStyles] = useState<BySeat<Style>>(() =>
    Object.fromEntries(seats.map((s) => {
      const p = t.session.players[s]
      return [s, p.type === 'ai' ? p.style ?? 'balanced' : 'balanced']
    })) as BySeat<Style>,
  )
  const [models, setModels] = useState<BySeat<number>>(() =>
    Object.fromEntries(seats.map((s) => {
      const p = t.session.players[s]
      return [s, p.type === 'ai' && p.level === 5 ? p.version : 1]
    })) as BySeat<number>,
  )
  const [policies, setPolicies] = useState<BySeat<Policy>>(() =>
    Object.fromEntries(seats.map((s) => {
      const p = t.session.players[s]
      return [s, p.type === 'ai' ? seatPolicy(p) : cfg.policy]
    })) as BySeat<Policy>,
  )
  const bots = seats.filter((s) => s !== cfg.human)
  const styled = bots.filter((s) => levels[policies[s]] >= 3)
  const searching = bots.filter((s) => levels[policies[s]] >= 4)
  const common = bots.every((s) => policies[s] === policies[bots[0]]) ? policies[bots[0]] : null
  const [individual, expand] = useState(!common)
  const memorySummary = bots.every((s) => samePerception(memory[s], memory[bots[0]]))
    ? memoryName(memory[bots[0]], presets)
    : bots.map((s) => wind(s) + ' ' + memoryName(memory[s], presets)).join(' · ')
  function changeSeat(s: Seat) {
    // 换座时，被替换的机器人随之换到原来的真人座位。
    setPolicies({ ...policies, [cfg.human]: policies[s], [s]: policies[cfg.human] })
    setSimulations({ ...simulations, [cfg.human]: simulations[s], [s]: simulations[cfg.human] })
    setStyles({ ...styles, [cfg.human]: styles[s], [s]: styles[cfg.human] })
    setModels({ ...models, [cfg.human]: models[s], [s]: models[cfg.human] })
    setMemory({ ...memory, [cfg.human]: memory[s], [s]: memory[cfg.human] })
    set({ ...cfg, human: s })
  }
  if (editing === 'memory')
    return (
      <PerceptionSettings
        bots={bots} presets={presets} memory={memory} onChange={setMemory} done={() => edit(null)}
      />
    )
  if (editing === 'rules')
    return (
      <RuleSettings
        t={t}
        rules={cfg.rules}
        onChange={(rules) => set({ ...cfg, rules })}
        done={() => edit(null)}
      />
    )
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        if (t.m13_mode) {
          run('new', { config: cfg })
          return
        }
        const players = Object.fromEntries(seats.map((s) => [
          s, s === cfg.human ? { type: 'human' } : {
            type: 'ai', level: levels[policies[s]], perception: memory[s],
            ...(levels[policies[s]] >= 3 && { style: styles[s] }),
            ...(policies[s] === 'monte_carlo' && simulations[s]),
            ...(policies[s] === 'personalized' && { version: models[s], budget: simulations[s].budget }),
          },
        ]))
        run('new', { config: { ...cfg, policy: common ?? cfg.policy }, players })
      }}
    >
      {t.m13_mode ? (
        <div className="row">
          <h3>三家对手</h3>
          <span className="policy">M13-A</span>
        </div>
      ) : <>
      <div className="row">
        <h3>机器人策略{!common && <small> · 混合</small>}</h3>
        <button type="button" className="link" aria-expanded={individual} onClick={() => expand(!individual)}>
          {individual ? '收起分座设置' : '分座设置'}
        </button>
      </div>
      <div className="policies">
        {strategies.map((policy) => (
          <button
            type="button"
            key={policy}
            aria-pressed={common === policy}
            onClick={() => {
              setPolicies({ A: policy, B: policy, C: policy, D: policy })
              set({ ...cfg, policy })
            }}
          >
            <strong>
              <b>L{levels[policy]}</b>{policyName[policy]}
              {common === policy && <Check size={17} />}
            </strong>
            <span>{descriptions[policy]}</span>
          </button>
        ))}
      </div>
      {individual && (
        <div className="bot-seats">
          {bots.map((s) => (
            <label key={s}>
              <span>{wind(s)}家 · {player(s, cfg.human)}</span>
              <select
                aria-label={wind(s) + '家策略'}
                value={policies[s]}
                onChange={(e) => setPolicies({ ...policies, [s]: e.target.value as Policy })}
              >
                {strategies.map((policy) => (
                  <option key={policy} value={policy}>{policyName[policy]}</option>
                ))}
              </select>
            </label>
          ))}
        </div>
      )}
      {styled.length > 0 && (
        <div className="l4-budget">
          <h3>打法风格 <small>影响机器人自己的开口、做牌与防守选择。</small></h3>
          <div className="bot-seats">
            {styled.map((s) => (
              <label key={s} className="style-select">{wind(s)}家
                <select aria-label={wind(s) + '家打法风格'} value={styles[s]}
                  onChange={(e) => setStyles({ ...styles, [s]: e.target.value as Style })}>
                  {Object.entries(styleNames).map(([key, name]) => <option key={key} value={key}>{name}</option>)}
                </select>
              </label>
            ))}
          </div>
        </div>
      )}
      {searching.length > 0 && (
        <div className="l4-budget">
          <h3>模拟打法与组数 <small>L4 默认使用「比赛名次」。L5 v2 估计对手风格，v3 比较开口、投皮和杠癞，v4 评估大和路线，v5 增加门子和二阶进张比较。L4 v7 起和 L5 的组数为上限。</small></h3>
          <div className="bot-seats">
            {searching.map((s) => {
              const personal = policies[s] === 'personalized'
              const { version, budget } = simulations[s]
              return (
                <div key={s} className="rollout-settings">
                  <span>{wind(s)}家</span>
                  {personal ? <select aria-label={wind(s) + '家对手模型'} value={models[s]}
                    onChange={(e) => setModels({ ...models, [s]: Number(e.target.value) })}>
                    <option value={1}>个人打法 v1</option><option value={2}>风格估计 v2</option><option value={3}>武汉策略 v3</option><option value={4}>大和路线 v4</option><option value={5}>牌效分析 v5</option>
                  </select> : <select
                    aria-label={wind(s) + '家模拟打法'}
                    value={version}
                    onChange={(e) => setSimulations({ ...simulations, [s]: { version: Number(e.target.value), budget } })}
                  >
                    {([9, 8, 7, 6, 5, 4, 3, 2, 1] as const).map((n) => <option key={n} value={n}>{n === 4 ? '比赛名次' : rolloutNames[n]}</option>)}
                  </select>}
                  <select
                    aria-label={wind(s) + '家模拟组数'}
                    value={budget.samples}
                    onChange={(e) => setSimulations({ ...simulations, [s]: { version, budget: { ...budget, samples: Number(e.target.value) } } })}
                  >
                    {[...new Set([4, 8, 16, 32, budget.samples])].sort((a, b) => a - b)
                      .filter((n) => n * budget.max_steps * budget.candidates <= 32768)
                      .map((n) => <option key={n} value={n}>{(personal || version >= 7) && '最多 '}{n} 组</option>)}
                  </select>
                </div>
              )
            })}
          </div>
        </div>
      )}
      </>}
      <div className="row match-choice">
        <h3>赛制</h3>
        <label><input type="checkbox" checked={cfg.rules.dealer_continues}
          onChange={(e) => set({ ...cfg, rules: { ...cfg.rules, dealer_continues: e.target.checked } })} />
          庄家和牌连庄
        </label>
        <div role="group" aria-label="赛制">
          <button type="button" aria-pressed={cfg.match_mode !== 'one_wind'} onClick={() => set({ ...cfg, match_mode: 'free' })}>自由对局</button>
          <button type="button" aria-pressed={cfg.match_mode === 'one_wind'} onClick={() => set({ ...cfg, match_mode: 'one_wind' })}>一风赛</button>
        </div>
      </div>
      {cfg.match_mode === 'one_wind' && (
        <p className="match-note">四圈共 16 庄，{cfg.rules.dealer_continues ? '连庄不推进庄次，荒庄轮庄' : '每副轮庄'}。从 0 分开始，允许负分，按总分排名。</p>
      )}
      {(['human', 'dealer'] as const).map((field) => (
        <div key={field} className="row field">
          <h3>{field === 'human' ? '我的座位' : '起始庄家'}</h3>
          <div className="segments">
            {seats.map((s) => (
              <button
                key={s}
                type="button"
                aria-pressed={s === cfg[field]}
                onClick={() => field === 'human' ? changeSeat(s) : set({ ...cfg, dealer: s })}
              >
                {wind(s)}
              </button>
            ))}
          </div>
        </div>
      ))}
      <div className="row">
        <h3>
          <label htmlFor="seed">牌墙种子</label>
        </h3>
        <button
          type="button"
          className="link"
          onClick={() => set({ ...cfg, seed: t.session.config.seed, bot_seed: t.session.config.bot_seed })}
        >
          沿用本副种子
        </button>
      </div>
      <div className="row">
        <input
          type="text"
          id="seed"
          placeholder="留空随机，可输入十进制整数"
          value={cfg.seed}
          inputMode="numeric"
          maxLength={78}
          pattern="0|[1-9][0-9]*"
          onChange={(e) => set({ ...cfg, seed: e.target.value.trim() })}
        />
        <button
          className="soft"
          type="button"
          title="随机生成"
          onClick={() =>
            set({
              ...cfg,
              seed: String(100000000 + (crypto.getRandomValues(new Uint32Array(1))[0] % 900000000)),
              bot_seed: '',
            })
          }
        >
          <Dices />
        </button>
      </div>
      {!t.m13_mode && <>
      <details>
        <summary>机器人种子{cfg.bot_seed ? ' · 已指定' : ''}</summary>
        <input
          type="text"
          value={cfg.bot_seed}
          aria-label="机器人种子"
          placeholder="留空按牌墙种子派生"
          maxLength={78}
          pattern="0|[1-9][0-9]*"
          onChange={(e) => set({ ...cfg, bot_seed: e.target.value.trim() })}
        />
      </details>
      <button type="button" className="rule-button" aria-label="感知与记忆" onClick={() => edit('memory')}>
        <Brain size={17} /> 感知与记忆 <span>{memorySummary}</span><ChevronRight size={16} />
      </button>
      </>}
      <RuleButton t={t} rules={cfg.rules} edit={() => edit('rules')} />
      <button className="gold start" type="submit">
        开始对局
        <ArrowRight />
      </button>
    </form>
  )
}

export function Archives({
  t,
  list,
  run,
  notify,
}: {
  t: Table
  list: Recent[]
  run: Run
  notify: (m: string) => void
}) {
  async function read(file?: File) {
    if (!file) return
    if (file.size > 4 * 1024 * 1024) return notify('文件不能超过 4 MB')
    try {
      run('import', { archive: JSON.parse(await file.text()) })
    } catch {
      notify('请选择 JSON 牌谱文件')
    }
  }
  return (
    <>
      <label className="drop">
        <Upload size={16} />
        导入牌谱
        <input
          type="file"
          accept=".json"
          onChange={(e) => {
            read(e.target.files?.[0])
            e.target.value = ''
          }}
        />
      </label>
      <h3>
        最近对局 <small>本机自动保存</small>
      </h3>
      <div className="records">
        {list.map((g) => (
          <button key={g.id} onClick={() => run('resume', { id: g.id })}>
            <span>
              <b>
                {wind(g.config.human)}家 · {g.config.match_mode === 'one_wind' && '一风赛 · '}第 {g.round} 副 · {g.ended ? '已结束' : '第 ' + g.rev + ' 步'}
              </b>
              <code>
                {strategySummary(g)} · {g.config.seed}
              </code>
            </span>
            <small>{t.game_id === g.id ? '当前' : new Date(g.at).toLocaleDateString('zh-CN')}</small>
          </button>
        ))}
      </div>
      <button className="soft start" disabled={!t.outcome} onClick={() => download(t, notify)}>
        <Download />
        {t.outcome ? '导出本副牌谱' : '本副结束后可导出'}
      </button>
    </>
  )
}
async function download(t: Table, notify: (m: string) => void) {
  try {
    const archive = await api<unknown>('export', { id: t.game_id })
    const a = document.createElement('a')
    a.href = URL.createObjectURL(new Blob([JSON.stringify(archive, null, 2)], { type: 'application/json' }))
    a.download = '武汉麻将-' + t.session.config.seed + '-' + t.game_id.slice(0, 6) + '.json'
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 5000)
  } catch {
    notify('牌谱导出失败')
  }
}

function fanItems(line: Entry['lines'][number]) {
  const totals = new Map<string, number>()
  for (const { kind, fan } of line.items) totals.set(kind, (totals.get(kind) ?? 0) + fan)
  return [...totals].map(([kind, fan]) => (
    <span key={kind}>
      {names[kind]} +{fan}
    </span>
  ))
}
function Liabilities({ items }: { items: Entry['liability'] }) {
  return seats.map((s) => {
    const reasons = items.filter((l) => l.seat === s).map((l) =>
      l.reason === 'xia_yu' ? '未下雨陪包' : names[l.reason] + (l.kind === 'pei_bao' ? '陪包' : '承包')
    )
    if (!reasons.length) return null
    return <p key={s}>{wind(s)}家 · {reasons.join('、')}{reasons.length > 1 && '（合计一份）'}</p>
  })
}
export function Settlement({
  t,
  run,
  review,
  setup,
  notify,
}: {
  t: Table
  run: Run
  review: () => void
  setup: () => void
  notify: (m: string) => void
}) {
  const o = t.outcome!,
    h = t.session.config.human,
    shape = t.winning_shape,
    rainExempt = o.entries.find((e) => e.rain_exempt)?.rain_exempt
  return (
    <div className="settlement">
      {t.competition && <CompetitionSummary t={t} />}
      <h3>
        {o.winner
          ? wind(o.winner) +
            '家和牌 · ' +
            (o.source?.type === 'dian_pao' ? wind(o.source.from!) + '家点炮' : names[o.source!.type])
          : '荒庄'}
      </h3>
      {rainExempt && <p className="shape">{wind(rainExempt)}家本张按要求下雨，免全求人承包。</p>}
      {shape && (
        <p className="shape">
          {[
            shape.size === 'da_hu' ? '大和' : '小和',
            shape.hard ? '硬和' : '软和',
            ...shape.patterns.filter((p) => p !== o.source?.type).map((p) => names[p]),
            '和 ' + tileName(shape.tile),
            ...(shape.replacements ?? []).map((r) => tileName(r.tile) + ' 作 ' + tileName(r.as)),
          ].join(' · ')}
        </p>
      )}
      {o.winner && (
        <div className="winning">
          {t.hands![o.winner].map((c, i) => (
            <Tile code={c} key={i} />
          ))}
          {t.position.melds[o.winner].map((m, i) => (
            <span className="meld" key={i} title={names[m.type]}>
              {(m.tiles ?? [undefined, undefined, undefined, undefined]).map((c, j) => (
                <Tile code={c} key={j} />
              ))}
            </span>
          ))}
        </div>
      )}
      {(t.competition?.standings.map((r) => r.seat) ?? seats).map((s, i) => (
        <div className="row total" key={s}>
          {t.competition && <strong className="placement">{t.competition.standings[i].rank}</strong>}
          <Mascot idx={(4 + seats.indexOf(s) - seats.indexOf(h)) % 4} />
          {wind(s)} · {player(s, h)}
          <b className={o.delta[s].num > 0 ? 'positive' : ''}>{points(o.delta[s], true)}</b>
          <span>累计 {score(t, s)}</span>
        </div>
      ))}
      {t.competition && <details><summary>逐副积分 · 已完成 {t.session.round} 副</summary><Scorecard t={t} /></details>}
      {o.entries.map((e, i) => (
        <details key={i} open>
          <summary>
            {wind(e.seat)}家{names[e.kind]}
            {e.jin_ding ? ' · 金顶' : ''}
          </summary>
          {e.lines.map((l) => (
            <div key={l.seat}>
              <b>
                对{wind(l.seat)}家　{l.fan != null ? l.fan + ' 番　' : ''}
                {points(l.base)} × {l.multiplier} = {points(l.amount)}
              </b>
              <p className="items">{fanItems(l)}</p>
            </div>
          ))}
          <Liabilities items={e.liability} />
        </details>
      ))}
      <div className="row">
        <button className="soft" onClick={review}>
          <History />
          复盘
        </button>
        <button className="soft" onClick={() => download(t, notify)}>
          <Download />
          导出
        </button>
        {t.competition?.finished ? (
          <button className="gold" onClick={setup}>再开一风</button>
        ) : (
          <button className="gold" onClick={() => run('next', { id: t.game_id, rev: t.rev })}>
            下一副 · {wind(o.next_dealer)}家{o.next_dealer === t.position.dealer ? '连庄' : '庄'}
          </button>
        )}
      </div>
    </div>
  )
}
