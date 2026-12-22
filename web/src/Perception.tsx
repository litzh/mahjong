import { useState } from 'react'
import { ArrowLeft, Brain } from 'lucide-react'
import { type BySeat, type Perception, type Seat, memoryName, samePerception, wind } from './model'

const labels = ['不记牌', '初学者', '普通玩家', '熟练玩家', '完整感知']
const countModes = {
  exact: ['准确统计', '计入全部弃牌，忘记归属的牌合并到公共牌池。'],
  approximate: ['近似统计', '每家最近三张照常记，更早的弃牌全桌每种只计一张。'],
  recent: ['只记最近', '只计入每家最近一张弃牌。'],
  none: ['不记弃牌', '忽略历史弃牌。仍能看到当前待响应的牌和公开牌组。'],
}
const fields = [
  ['discard_owner_memory', '弃牌归属', '记得每家最近打过哪些牌。更早的牌只保留统计。', 82],
  ['discard_order_memory', '弃牌顺序', '在仍记得归属的牌中，保留最近几张的先后顺序。', 82],
  ['meld_source_memory', '副露来源', '记得每家最近几次开口由谁供牌，牌组始终可见。', 4],
] as const

type Props = {
  bots: Seat[]
  presets: Perception[]
  memory: BySeat<Perception>
  onChange: (next: BySeat<Perception>) => void
  done: () => void
}

export function PerceptionSettings({ bots, presets, memory, onChange, done }: Props) {
  const [seat, select] = useState(bots[0])
  const active = memory[seat]
  const allSame = bots.every((s) => samePerception(memory[s], active))
  const update = (patch: Partial<Perception>) => onChange({ ...memory, [seat]: { ...active, ...patch } })
  const wall = active.wall
  return (
    <section className="rule-settings memory-settings">
      <div className="row">
        <strong><Brain size={17} /> 感知与记忆</strong>
        <button
          className="link"
          disabled={allSame}
          onClick={() => onChange({ ...memory, ...Object.fromEntries(bots.map((s) => [s, active])) })}
        >
          同步给其他两家
        </button>
      </div>
      <p>选择机器人，再套用预设或单独调整。感知设置独立于策略等级。</p>
      <div className="memory-buttons">
        {bots.map((s) => (
          <button key={s} aria-label={wind(s) + '家感知'} aria-pressed={s === seat} onClick={() => select(s)}>
            {wind(s)}家 <b>{memoryName(memory[s], presets)}</b>
          </button>
        ))}
      </div>
      <div className="memory-buttons presets">
        {presets.map((p, i) => (
          <button key={i} aria-pressed={samePerception(p, active)} onClick={() => update(p)}>
            <b>M{i}</b>{labels[i]}
          </button>
        ))}
      </div>
      <div className="rule-list">
        <label className="rule-row">
          <div>弃牌统计<small>{countModes[active.discard_count][1]}</small></div>
          <select aria-label="弃牌统计" value={active.discard_count}
            onChange={(e) => update({ discard_count: e.target.value as Perception['discard_count'] })}>
            {Object.entries(countModes).map(([mode, [label]]) => <option key={mode} value={mode}>{label}</option>)}
          </select>
        </label>
        {fields.map(([key, name, description, max]) => (
          <label className="rule-row" key={key}>
            <div>{name}<small>{description}</small></div>
            <select
              aria-label={name}
              disabled={key !== 'meld_source_memory' && (active.discard_count === 'none' ||
                (key === 'discard_order_memory' && active.discard_owner_memory === 0))}
              value={active[key] ?? ''}
              onChange={(e) => update({ [key]: e.target.value === '' ? null : Number(e.target.value) })}
            >
              <option value="">无限</option>
              <option value="0">不记</option>
              {Array.from({ length: Math.max(max, active[key] ?? 0) }, (_, i) =>
                <option value={i + 1} key={i}>每家最近 {i + 1} {max === 4 ? '次' : '张'}</option>)}
            </select>
          </label>
        ))}
        <label className="rule-row">
          <div>牌墙余量<small>只影响所见余量，能否补牌仍遵守本副规则。</small></div>
          <select aria-label="牌墙余量" value={wall.mode === 'bucket' ? wall.size : wall.mode}
            onChange={(e) => {
              const mode = e.target.value
              update({ wall: mode === 'exact' || mode === 'stage' || mode === 'unknown'
                ? { mode } : { mode: 'bucket', size: Number(mode) } })
            }}>
            <option value="exact">精确张数</option>
            <option value="stage">只看阶段</option>
            <option value="unknown">未知</option>
            {Array.from({ length: 81 }, (_, i) => <option key={i} value={i + 2}>每 {i + 2} 张一档</option>)}
          </select>
        </label>
      </div>
      <div className="row rule-footer">
        <small>只影响机器人。你的算牌辅助始终使用完整的本人视角。</small>
        <button type="button" className="gold" onClick={done}><ArrowLeft size={16} /> 返回开局</button>
      </div>
    </section>
  )
}
