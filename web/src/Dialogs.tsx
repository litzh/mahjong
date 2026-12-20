import { useEffect, useRef, useState, type ReactNode } from 'react'
import { ArrowRight, Check, Dices, Download, History, Upload, X } from 'lucide-react'
import {
  type Config,
  type Entry,
  type Table,
  api,
  defaults,
  names,
  player,
  points,
  score,
  seats,
  tileName,
  wind,
} from './model'
import { Mascot, Tile } from './Art'

import { RuleButton, RuleSettings } from './Rules'

export type ModalKind = 'rules' | 'new' | 'files' | 'result' | null
export type Recent = { id: string; at: number; config: Config; round: number; rev: number; ended: boolean }
type Run = (op: string, params: object) => void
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
    rules: t.position.rules,
    seed: '',
    bot_seed: '',
  })
  const [editing, edit] = useState(false)
  if (editing)
    return (
      <RuleSettings
        t={t}
        rules={cfg.rules}
        onChange={(rules) => set({ ...cfg, rules })}
        done={() => edit(false)}
      />
    )
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        run('new', { config: cfg })
      }}
    >
      <h3>机器人策略</h3>
      <div className="policies">
        {(['basic', 'uniform'] as const).map((policy) => (
          <button
            type="button"
            key={policy}
            aria-pressed={cfg.policy === policy}
            onClick={() => set({ ...cfg, policy })}
          >
            <strong>
              {policy === 'basic' ? '基础随机' : '完全随机'}
              {cfg.policy === policy && <Check size={17} />}
            </strong>
            <span>
              {policy === 'basic'
                ? '有和必和，优先杠皮，尽量留癞，兼顾推金与下雨。'
                : '从全部合法动作中等概率抽取，可能放弃和牌。'}
            </span>
          </button>
        ))}
      </div>
      {(['human', 'dealer'] as const).map((field) => (
        <div key={field} className="row field">
          <h3>{field === 'human' ? '我的座位' : '起始庄家'}</h3>
          <div className="segments">
            {seats.map((s) => (
              <button
                key={s}
                type="button"
                aria-pressed={s === cfg[field]}
                onClick={() => set({ ...cfg, [field]: s })}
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
      <RuleButton t={t} rules={cfg.rules} edit={() => edit(true)} />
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
                {wind(g.config.human)}家 · 第 {g.round} 副 · {g.ended ? '已结束' : '第 ' + g.rev + ' 步'}
              </b>
              <code>
                {g.config.policy === 'basic' ? '基础' : '完全'}随机 · {g.config.seed}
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
export function Settlement({
  t,
  run,
  review,
  notify,
}: {
  t: Table
  run: Run
  review: () => void
  notify: (m: string) => void
}) {
  const o = t.outcome!,
    h = t.session.config.human,
    shape = t.winning_shape
  return (
    <div className="settlement">
      <h3>
        {o.winner
          ? wind(o.winner) +
            '家和牌 · ' +
            (o.source?.type === 'dian_pao' ? wind(o.source.from!) + '家点炮' : names[o.source!.type])
          : '荒庄'}
      </h3>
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
      {seats.map((s) => (
        <div className="row total" key={s}>
          <Mascot idx={(4 + seats.indexOf(s) - seats.indexOf(h)) % 4} />
          {wind(s)} · {player(s, h)}
          <b className={o.delta[s].num > 0 ? 'positive' : ''}>{points(o.delta[s], true)}</b>
          <span>累计 {score(t, s)}</span>
        </div>
      ))}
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
          {e.liability.map((l) => (
            <p key={l.seat}>
              {wind(l.seat)}家{l.kind === 'cheng_bao' ? '承包' : '赔包'} · {names[l.reason]}
            </p>
          ))}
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
        <button className="gold" onClick={() => run('next', { id: t.game_id, rev: t.rev })}>
          下一副 · {wind(o.next_dealer)}家庄
        </button>
      </div>
    </div>
  )
}
