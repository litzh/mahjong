import type { Rules } from './Rules'

export const seats = ['A', 'B', 'C', 'D'] as const
export type Seat = (typeof seats)[number]
export type BySeat<T> = Record<Seat, T>
export const policyName = { uniform: '完全随机', basic: '基础随机', heuristic: '初级 AI', intermediate: '中级 AI' }
export type Policy = keyof typeof policyName
export const levels = { uniform: 0, basic: 1, heuristic: 2, intermediate: 3 } as const
export type Perception = {
  discard_owner_memory: number | null
  discard_order_memory: number | null
  discard_count: 'exact' | 'approximate' | 'recent' | 'none'
  meld_source_memory: number | null
  wall: { mode: 'exact' | 'stage' | 'unknown' } | { mode: 'bucket'; size: number }
}
export type Players = BySeat<{ type: 'human' } | {
  type: 'ai'
  strategy: 'uniform' | 'basic' | 'heuristic'
  level: 0 | 1 | 2 | 3
  perception?: Perception
}>
export type Config = {
  rules?: Rules
  human: Seat
  dealer: Seat
  seed: string
  bot_seed: string
  policy: Policy
}
export const defaults: Config = { human: 'A', dealer: 'A', seed: '', bot_seed: '', policy: 'basic' }
export type Action = { type: string; tile?: string; use?: string[]; replace?: boolean }
export type Meld = { type: string; tiles?: string[]; from?: Seat; take?: string }
type Fraction = { num: number; den: number }
export type Entry = {
  kind: string
  seat: Seat
  jin_ding: boolean
  delta: BySeat<Fraction>
  lines: {
    seat: Seat
    fan: number | null
    items: { kind: string; fan: number }[]
    base: Fraction
    multiplier: number
    amount: Fraction
  }[]
  liability: { seat: Seat; kind: string; reason: string }[]
}
export type Outcome = {
  winner: Seat | null
  kind: string
  source?: { type: string; from?: Seat }
  entries: Entry[]
  delta: BySeat<Fraction>
  next_dealer: Seat
}
export type GameEvent = {
  type: string
  rev: number
  seat?: Seat
  dealer?: Seat
  dice?: number[]
  tile?: string
  indicator?: string
  source?: string
  meld?: Meld
  entry?: Entry
  replace?: boolean
}
type GuoShui = 'jin_ding_only' | 'blocked'
type Position = {
  rules: Rules
  replay_version?: number
  phase: string
  actor?: Seat
  dealer: Seat
  wall_left: number
  hand: string[]
  tui_jin_missed?: boolean
  guo_shui?: GuoShui | Record<string, GuoShui>
  hand_sizes: BySeat<number>
  indicator: string
  pi: string[]
  lai: string
  melds: BySeat<Meld[]>
  singles: BySeat<string[]>
  rivers: BySeat<string[]>
  open_meld_count: BySeat<number>
  drawn?: { tile: string; source: string }
  pending?: { from: Seat; tile: string }
}
export type Table = {
  game_id: string
  rev: number
  default_rules: Rules
  perception_presets: Perception[]
  position: Position
  legal_actions: Action[]
  needs_input: boolean
  peng_peng_all_wait: boolean
  fixed: BySeat<number>
  events: GameEvent[]
  hands?: BySeat<string[]>
  outcome?: Outcome
  duties: { push: boolean; rain: number[]; withheld: boolean }
  winning_shape?: {
    tile: string
    size: string
    hard: boolean
    patterns: string[]
    replacements: { tile: string; as: string }[] | null
  }
  session: { config: Config; players: Players; round: number; balance: number[]; previous: Seat | null }
}
// L2、L3 的存档共享 heuristic 算法，按等级还原整桌和分座选项。
export function seatPolicy(p: Extract<Players[Seat], { type: 'ai' }>): Policy {
  return p.level === 3 ? 'intermediate' : p.strategy
}
// 旧版最近对局索引只有整桌策略。
export function strategySummary({ config, players }: { config: Config; players?: Players }) {
  if (!players) return policyName[config.policy]
  const bots = seats.flatMap((s) => {
    const p = players[s]
    return p.type === 'ai' ? [seatPolicy(p)] : []
  })
  return bots.every((p) => p === bots[0]) ? policyName[bots[0]] : '混合策略'
}
export function samePerception(a: Perception, b: Perception) {
  return a.discard_owner_memory === b.discard_owner_memory &&
    a.discard_order_memory === b.discard_order_memory &&
    a.discard_count === b.discard_count &&
    a.meld_source_memory === b.meld_source_memory &&
    a.wall.mode === b.wall.mode &&
    (a.wall.mode !== 'bucket' || (b.wall.mode === 'bucket' && a.wall.size === b.wall.size))
}
export function memoryName(config: Perception, presets: Perception[]) {
  const level = presets.findIndex((p) => samePerception(p, config))
  return level < 0 ? '自定义' : 'M' + level
}
export function seatStrategy(t: Table, s: Seat) {
  const p = t.session.players[s]
  if (p.type === 'human') return '我'
  const m = p.perception ? memoryName(p.perception, t.perception_presets) : 'M4'
  return policyName[seatPolicy(p)] + ' · ' + m + ' 感知'
}
export type Judgment = {
  can_hu: boolean | null
  source: { type: string; from?: Seat }
  fan_by_seat?: Partial<BySeat<number | null>>
  reasons?: { seat?: Seat; code: string; fan?: number }[]
}
type Wait = { tile: string; unseen: number; by_source: Judgment[] }
export type Progress = {
  shanten: number
  special_shanten: number
  unseen_total?: number
  improvements?: { tile: string; unseen: number }[]
  live_waits?: number | null
  openings?: number
  fixed_fan?: number
  follow_up?: Action | null
  replacement?: { pool: number; improving: number; winning: number | null; wall_after: number } | null
  tactics?: {
    stance: 'attack' | 'balanced' | 'defend'
    waits: Wait[]
    hard_draw_shortfall: Partial<BySeat<number | null>>
    threats: Partial<BySeat<{ openings: number; risk_points: number; suit: string | null; possible_win: boolean | null }>>
    routes: {
      peng_peng_hu: number | null
      qing_yi_se: Record<'w' | 'b' | 't', number | null>
      feng_yi_se: number | null
      jiang_yi_se: number | null
    }
  }
}
export type Candidate = {
  action: Action
  probability: number
  score: number | null
  reasons: string[]
  terms?: { code: string; value: number; points: number }[]
  facts?: Progress
}
export type Analysis = {
  progress: Progress
  advice?: { candidates: Candidate[] }
  advice_l3?: { candidates: Candidate[] }
  counts: Record<string, { unseen: number }>
  options?: { action: Action; waits: Wait[] }[]
  waits?: Wait[]
  current?: Judgment
}
export const wind = (s: Seat) => '东南西北'[seats.indexOf(s)]
export const player = (s: Seat, h: Seat) =>
  s === h ? '我' : ['阿橘', '小满', '团团', '阿竹'][(4 + seats.indexOf(s) - seats.indexOf(h)) % 4]
export const order = (h: Seat) => seats.map((_, i) => seats[(seats.indexOf(h) + i) % 4])
export const names: Record<string, string> = {
  INVALID_PAIR: '将牌不符合要求',
  LAI_NOT_CLAIMABLE: '癞子不能接和',
  chi: '吃',
  peng: '碰',
  dian_gang: '点杠',
  jia_gang: '加杠',
  an_gang: '暗杠',
  hu: '和牌',
  pass: '过',
  discard: '打出',
  turn: '行牌',
  claim: '舍牌响应',
  rob: '抢杠',
  ended: '本副结束',
  hai_di: '海底',
  zi_mo: '自摸',
  dian_pao: '点炮',
  qiang_gang: '抢杠',
  gang_shang_hua: '杠上花',
  huang_zhuang: '荒庄',
  hard: '硬和',
  dealer: '庄家',
  open_meld: '开口',
  pi: '皮子杠',
  lai: '癞子杠',
  peng_peng_hu: '碰碰和',
  qing_yi_se: '清一色',
  jiang_yi_se: '将一色',
  feng_yi_se: '风一色',
  quan_qiu_ren: '全求人',
  qi_pi: '七皮',
  shi_gang: '十杠',
  tui_jin: '推金',
  xia_yu: '下雨',
  NOT_OPENED: '尚未开口',
  PI_IN_HAND: '手中有皮子',
  TOO_MANY_LAI: '小和不能有多张癞子',
  NO_UNSEEN_COPIES: '无未见牌',
  PENG_PENG_HU_SELF_DRAW_ONLY: '见字和，仅可自摸或抢杠',
  GUO_SHUI_JIN_DING_ONLY: '已过水，只能和金顶点炮',
  TUI_JIN_STOP_HU: '漏推后本副停和',
  GUO_SHUI_BLOCKED: '已放过金顶，暂不能和点炮',
  INVALID_SHAPE: '牌型不成立',
  NOT_COMPLETE: '牌型不成立',
  NO_JIANG: '缺少有效将牌',
}
export const label = (a: Action) =>
  a.type === 'dan_gang' ? (a.replace ? '杠并补牌' : '打出不补') : names[a.type]
export const tileName = (t: string) =>
  t[1] === 'z'
    ? ['', '东风', '南风', '西风', '北风', '红中', '发财', '白板'][+t[0]]
    : t[0] + ({ w: '万', b: '筒', t: '条' } as Record<string, string>)[t[1]]
export function points(q: Fraction, plus = false) {
  return (plus && q.num > 0 ? '+' : '') + q.num + (q.den === 1 ? '' : '/' + q.den)
}
export function score(t: Table, s: Seat) {
  let n = t.session.balance[seats.indexOf(s)]
  for (const e of t.events)
    if (e.entry) {
      const q = e.entry.delta[s]
      n += q.num * (6 / q.den)
    }
  const d = n % 6 === 0 ? 6 : n % 3 === 0 ? 3 : n % 2 === 0 ? 2 : 1
  return points({ num: n / d, den: 6 / d }, true)
}
export class ApiError extends Error {
  constructor(
    public code: string,
    message: string,
  ) {
    super(message)
  }
}
export async function api<T = Table>(op: string, params: object = {}): Promise<T> {
  const res = await fetch('/api', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ op, ...params }),
  })
  const json = await res.json().catch(() => null)
  if (!res.ok) throw new ApiError(json?.code, json?.message ?? '请求失败，请检查牌谱或本地服务')
  return json as T
}
export function handFor(t: Table) {
  const p = t.position
  const hand = p.hand.slice()
  if (p.drawn) {
    const i = hand.indexOf(p.drawn.tile)
    if (i >= 0) hand.push(...hand.splice(i, 1))
  }
  return hand
}
