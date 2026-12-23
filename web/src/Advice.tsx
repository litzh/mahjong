import { useState } from 'react'
import { Bot } from 'lucide-react'
import { Tile } from './Art'
import { type Action, type Analysis, type Candidate, type BigHand, bigNames, type Efficiency, type Evaluation, type Progress, type Seat, type StabilityCheck, type Style, styleNames, label, personalName, routes, rolloutNames, seats, tileName, wind } from './model'

function describe(a: Action) {
  if (a.use) return '吃 ' + a.use.map(tileName).join('、')
  if (!a.tile) return label(a)
  const tile = tileName(a.tile)
  if (a.type === 'dan_gang') return a.replace ? '杠' + tile + '补牌' : '打' + tile + '不补'
  return label(a) + tile
}
const distance = (n: number) => n < 0 ? '已成型' : n + ' 向听'
const explanations: Record<string, string> = {
  CLAIM_PREFERENCE: '按打法风格调整吃碰意愿',
  FIRST_OPEN: '首次开口',
  NATURAL_PAIR: '保留一对 258 将',
  SPEND_LAI: '会打出癞子',
  MISS_RAIN: '漏下雨，有陪包风险',
  RAIN: '履行下雨义务',
  RAIN_EXEMPTION: '若清一色单钓的这家和牌，本张免全求人承包',
  RETAIN_PI_RISK: '应推金却留皮，有承包风险',
  PUSH_PI: '履行推金义务',
  ROB_RISK: '有被抢杠的风险',
  FEED_SUIT: '可能给同门两口的对手第三口，有承包风险',
  FULL_HAND_LIABILITY: '这张二五八可能触发全求人承包，手中仍有非普通将牌',
  ASSIST_OPPONENT: '新增番数可能让对手硬自摸达到起和或金顶门槛',
  REDUCE_CLOSED_LOSS: '降低未开口时的赔付风险',
  INTERIM: '可触发途中结算',
  WIN: '已满足和牌条件',
  SKIP_FOR_WIN: '当前可以和牌',
}

function explanation(candidate: Candidate, best: Candidate, second?: Candidate) {
  const facts = candidate.facts
  const extra = facts?.replacement
  const parts: string[] = []
  if (facts?.follow_up) parts.push('若生效，可再' + describe(facts.follow_up))
  for (const code of candidate.reasons) {
    if (explanations[code]) parts.push(explanations[code])
  }
  const gain = candidate.terms?.find((t) => t.code === 'FAN_GAIN')
  if (gain) parts.push('公开番数增加 ' + gain.value + ' 番')
  if (extra) {
    if (extra.winning) parts.push('未见牌中有 ' + extra.winning + ' 张可杠上花')
    else if (extra.improving) parts.push('未见牌中有 ' + extra.improving + ' 张补入后可降低向听数')
    else parts.push('可再补一张')
  }
  if (facts?.shanten === 0) {
    if (!facts.openings) parts.push('尚未开口，不能报和')
    else if (facts.live_waits) parts.push('其中 ' + facts.live_waits + ' 张至少有一种可和来源')
    else if (facts.live_waits === 0) parts.push('暂无未见且能报和的牌')
  }
  const other = candidate === best ? second : best
  if (facts && other?.facts && (candidate !== best || !extra)) {
    const gap = facts.shanten - other.facts.shanten
    const diff = (facts.unseen_total ?? 0) - (other.facts.unseen_total ?? 0)
    const target = candidate === best ? describe(other.action) : '建议动作'
    if (gap) parts.push('比' + target + (gap > 0 ? '多 ' : '少 ') + Math.abs(gap) + ' 向听')
    else if (diff) parts.push('与' + target + '向听数相同，未见进张' + (diff > 0 ? '多 ' : '少 ') + Math.abs(diff) + ' 张')
    else if ((candidate.wuhan?.priority ?? candidate.score) === (other.wuhan?.priority ?? other.score)) parts.push('与' + describe(other.action) + '评分相同')
  }
  return parts.join('。')
}

function ProgressLine({ facts }: { facts: Progress }) {
  return (
    <div className="progress-line">
      <strong>{distance(facts.shanten)}</strong>
      {facts.special_shanten !== facts.shanten && <span>特殊 {distance(facts.special_shanten)}</span>}
      {facts.unseen_total != null && <span>未见进张 {facts.unseen_total} 张</span>}
    </div>
  )
}

function Tactics({ plan }: { plan: NonNullable<Progress['tactics']> }) {
  const r = plan.routes
  const routes = Object.entries({
    碰碰和: r.peng_peng_hu, 将一色: r.jiang_yi_se, 风一色: r.feng_yi_se,
    万子清一色: r.qing_yi_se.w, 饼子清一色: r.qing_yi_se.b, 条子清一色: r.qing_yi_se.t,
  }).filter(([, n]) => n != null && n <= 2).sort((a, b) => a[1]! - b[1]!)
  const gaps = seats.flatMap((seat) => {
    const n = plan.hard_draw_shortfall[seat]
    return n ? [wind(seat) + '家差 ' + n + ' 番'] : []
  })
  return (
    <div className="tactics">
      <strong>{{ attack: '优先进攻', balanced: '攻守兼顾', defend: '优先防守' }[plan.stance]}</strong>
      {routes.length > 0 && <div>大和方向 · {routes[0][0]} {distance(routes[0][1]!)}</div>}
      {!plan.waits.length && gaps.length > 0 && <div>按小和硬自摸估算，{gaps.join('、')}</div>}
      {plan.waits.map((w) => {
        const wins = w.by_source.filter((j) => j.can_hu)
          .map((j) => j.source.from ? wind(j.source.from) + '家点炮' : '自摸')
        return <div key={w.tile}>{tileName(w.tile)} · {wins.join('、') || '暂无可和来源'}</div>
      })}
      {seats.map((seat) => {
        const t = plan.threats[seat]
        if (t?.possible_win === false) return <div key={seat}>{wind(seat)}家四口已明，排除和这张牌</div>
        if (!t?.risk_points) return null
        return <div key={seat}>{wind(seat)}家已开 {t.openings} 口{t.suit && '，同门副露'} · 风险扣 {t.risk_points} 分</div>
      })}
      <small>风险为公开信息估计，扣分只影响本次评分。</small>
    </div>
  )
}

const signed = (n: number) => (n > 0 ? '+' : '') + Number(n.toFixed(2))
const interval = (ci: [number, number]) => signed(ci[0]) + ' 至 ' + signed(ci[1])

type SearchResult = NonNullable<Evaluation['search']>
function PersonalModels({ players }: { players: SearchResult['personal'] }) {
  if (!players) return null
  const factor = (n: number) => '×' + (n / 100).toFixed(2)
  return (
    <details className="opponent-models personal-models" onToggle={(event) => {
      if (event.currentTarget.open) event.currentTarget.scrollIntoView({ block: 'start' })
    }}>
      <summary>各家选牌习惯</summary>
      {seats.map((s) => {
        const h = players[s]
        if (!h) return null
        const { current: c, previous: p, weights: w } = h
        return (
          <div key={s}>
            <b>{wind(s)}家</b> · 本副吃 {c.chi}，碰杠 {c.peng}，牌河 {c.discards} 张
            {h.previous_hands > 0 && <div>此前 {h.previous_hands} 副 · 吃 {p.chi}，碰杠 {p.peng}，牌河 {p.discards} 张</div>}
            {h.style && <div className="style-estimate">
              估计风格 · {(Object.keys(styleNames) as Style[]).map((key) =>
                styleNames[key] + ' ' + (h.style![key] / 10).toFixed(1) + '%').join('，')}
            </div>}
            {h.random_guard ? <div>可能偏随机，沿用基础权重。</div>
              : Object.values(w).every((v) => v === 100) ? <div>暂不调整选牌权重。</div>
              : <>
                <div>吃 {factor(w.chi)} · 碰杠 {factor(w.peng)}</div>
                <div>弃幺九字 {factor(w.outer)} · 弃将 {factor(w.jiang)}</div>
              </>}
          </div>
        )
      })}
      <small>只统计公开牌河与明副露。倍数作用于模拟中的备选动作，越大越倾向选择该类动作。</small>
    </details>
  )
}

function OpponentModels({ mixes }: { mixes: SearchResult['opponents'] }) {
  if (!mixes) return null
  const calibrated = seats.some((s) => mixes[s]?.evidence)
  return (
    <details className="opponent-models" onToggle={(event) => {
      if (event.currentTarget.open) event.currentTarget.scrollIntoView({ block: 'start' })
    }}>
      <summary>各家模拟打法</summary>
      {seats.map((s) => {
        const m = mixes[s]
        if (!m) return null
        const e = m.evidence
        if (e) {
          const sum = e.likelihood.reduce((a, b) => a + b, 0)
          const clues = [
            m.opening_discards && '牌河前 ' + m.opening_discards + ' 张',
            e.links && '疑似拆搭 ' + e.links + ' 次',
            e.chi && '吃 ' + e.chi,
            e.peng && '碰或加杠 ' + e.peng,
            e.kong && '点杠 ' + e.kong,
            e.previous_hands && '此前 ' + e.previous_hands + ' 副',
          ].filter(Boolean)
          return (
            <div key={s}>
              <b>{wind(s)}家</b> · {clues.length ? clues.join(' · ') : '暂无线索，三档等权'}
              <div>估计 {e.likelihood.map((x, i) => 'L' + (i + 1) + ' ' + (100 * x / sum).toFixed(0) + '%').join(' · ')}</div>
              <div>模拟 {m.basic} 组基础 · {m.shape} 组牌形 · {m.adaptive} 组攻防</div>
            </div>
          )
        }
        const total = m.basic + m.shape + m.adaptive
        const pct = (x: number) => (100 * x / total).toFixed(1) + '%'
        return (
          <div key={s}>
            {wind(s)}家 · {m.opening_discards ? '依据牌河前 ' + m.opening_discards + ' 张' : '缺少有序弃牌，三档等权'}
            <div>基础 {pct(m.basic)} · 牌形 {pct(m.shape)} · 攻防 {pct(m.adaptive)}</div>
          </div>
        )
      })}
      <small>{calibrated
        ? '等级由公开行为估计。每档玩家可能采用多种打法，模拟组数按实测动作分布分配。'
        : '每组模拟按这些比例为三家分别抽取打法。比例只反映本副线索。'}</small>
    </details>
  )
}

function Inference({ signals }: { signals: NonNullable<Evaluation['search']>['inference'] }) {
  if (!signals) return null
  if (!Object.keys(signals).length) return <small>暂无线索，均匀采样。</small>
  return (
    <details className="inference">
      <summary>各家持牌线索</summary>
      {seats.map((s) => {
        const x = signals[s]
        if (!x) return null
        const weight = x.read_weight === 0 ? '不推断牌形' : x.read_weight <= 2 ? '弱' : x.read_weight <= 4 ? '中' : '强'
        const patterns = [
          x.qing_suit && '清一色（' + ({ w: '万', b: '筒', t: '条' })[x.qing_suit] + '）',
          x.peng_peng && '碰碰和',
          x.jiang_yi_se && '将一色',
          x.feng_yi_se && '风一色',
        ].filter(Boolean)
        return (
          <div key={s}>
            {wind(s)}家 · 记得 {x.known_discards} 张弃牌 · {x.open_melds} 口
            <div>{x.read_weight === 0 ? weight : '推断权重' + weight}
              {x.read_weight > 0 && patterns.length > 0 && '，可能做' + patterns.join('、')}
            </div>
          </div>
        )
      })}
      <small>只根据本局可见打法调整采样权重，实际手牌仍未知。</small>
    </details>
  )
}

function Placement({ context, seat, current }: {
  context: NonNullable<NonNullable<Evaluation['search']>['wind']>
  seat: Seat
  current: Candidate
}) {
  const { scores, remaining, rank, leader, compared_to, changed, net_choice, ci95 } = context
  const units = (s: Seat) => scores[s].num * (6 / scores[s].den)
  const gap = (units(seat) - Math.max(...seats.filter((s) => s !== seat).map(units))) / 6
  const margin = gap === 0 ? '并列第一' : gap > 0
    ? '领先第二名 ' + Number(gap.toFixed(2)) + ' 分'
    : '距第一名 ' + Number((-gap).toFixed(2)) + ' 分'
  const outcome = current.estimate?.wind
  return (
    <div className="placement-advice">
      <b>{remaining === 1 ? '末庄' : '含本庄还剩 ' + remaining + ' 庄'} · {gap === 0 ? margin : '当前第 ' + rank + ' 名'}</b>
      {gap !== 0 && <div>{margin}</div>}
      {outcome && <>
        <div>预计最终名次 <b>{outcome.projected_rank.toFixed(2)}</b></div>
        <div>模拟结束时居首 {(outcome.first_rate * 100).toFixed(1)}%（含并列）</div>
        {outcome.finish_rate < 1 && <small>{outcome.finish_rate > 0 ? '部分样本仍在连庄。' : ''}未打完一风的样本按分差和剩余庄次估算名次。</small>}
      </>}
      <small>{describe(leader)} 相对 {describe(compared_to)} 的名次提升 95% 区间为 {interval(ci95)}。
        {changed ? '从' + describe(net_choice) + '改选' + describe(leader) + '。'
          : describe(leader) === describe(net_choice) ? '沿用净分建议。' : '未满足改选条件，保留净分建议。'}
      </small>
    </div>
  )
}

function Review({ check, goal }: { check: StabilityCheck; goal: string }) {
  const reasons = {
    pilot_disagrees: '首批未选出相同动作',
    not_confirmed: '后批优势消失',
    single_gain: '去掉后批最高收益后优势消失',
    defense: '加重最差损失后优势消失',
    confirmed: '通过复核',
  }
  return (
    <small>{goal} · 首批 {signed(check.pilot_delta)}，后批 {signed(check.confirmation_delta)}。
      {check.strong_threats.length > 0 && '对疑似强手' + check.strong_threats.map(wind).join('、') + '家的风险上升。'}
      {reasons[check.outcome]}{check.outcome === 'confirmed' ? '。' : '，放弃这次改选。'}
    </small>
  )
}

function riskPercent(p: number) {
  return p < 0.0001 ? '低于 0.01%' : (p * 100).toFixed(2) + '%'
}

function BigHandPlan({ plan, rows, current }: { plan: BigHand; rows: Candidate[]; current: Candidate }) {
  const reasons = {
    duty: '有漏推或漏雨风险', liability: '可能喂第三口或触发全求人承包',
    live_wait: '会减少活听张数', danger: '本张或后续出牌风险较高',
  }
  const other = rows.find(c => c !== current && c.action.type === 'pass')
  return (
    <div className="tactics big-hand-plan">
      <strong>大和路线</strong>
      {plan.paths.map(p => <div key={p.pattern}>
        <b>{bigNames[p.pattern]}</b> · {distance(p.shanten)}
        <div>未见进张 {p.unseen} 张{p.live != null && ' · 可和本牌型 ' + p.live + ' 张'}</div>
      </div>)}
      {!plan.paths.length && <div>没有接近成牌的大和路线</div>}
      {!!plan.lost.length && <div>{other ? '相比过牌，' : ''}将放弃{plan.lost.map(k => bigNames[k]).join('、')}</div>}
      {plan.guard && plan.paths.length > 0 && <div>{reasons[plan.guard]}，不加做牌分</div>}
      {plan.adjustment > 0 && <div>保留{bigNames[plan.paths[0].pattern]} · 初筛 {signed(plan.adjustment)}</div>}
      <small>只列两向听以内、且比最快路线至多慢一步的牌型。未见牌包含他家暗牌。</small>
    </div>
  )
}

function EfficiencyPlan({ plan, rows }: { plan: Efficiency; rows: Candidate[] }) {
  const names = { open: '两面', gap: '坎张', edge: '边张', pair: '对子', jiang: '将对' }
  const guards = {
    distance: '已听牌或向听数不同', liability: '有承包或陪包风险',
    danger: '增加点炮风险或损失', exhausted: '没有未见进张',
  }
  const links = plan.blocks.flatMap(b => b.links)
  return (
    <div className="tactics efficiency-plan">
      <strong>门子与进张</strong>
      {links.filter(l => l.used).map(l => <div key={l.tiles.join()}>
        {l.tiles.map(tileName).join('')} · {names[l.kind]} · {l.outs.map(tileName).join('、') || '无进张'}（{l.unseen} 张）
      </div>)}
      {plan.guard && <div>{guards[plan.guard]}，不加牌效分</div>}
      {plan.second && <>
        <div>二阶进张平均 <b>{plan.second.mean.toFixed(2)}</b> 张</div>
        <details>
          <summary>比较舍牌与下一次进张</summary>
          {rows.map(c => c.wuhan?.efficiency?.second && <div key={c.action.tile}>
            {describe(c.action)} · 当前 {c.facts?.unseen_total} 张 · 进张后平均 {c.wuhan.efficiency.second.mean.toFixed(2)} 张
          </div>)}
          <strong>当前选择的摸打明细</strong>
          {plan.second.steps.map(s => <div key={s.draw}>
            摸{tileName(s.draw)}（余 {s.copies} 张）{s.discard && '打' + tileName(s.discard)} · {s.unseen} 张
          </div>)}
          <small>仅算摸到有效牌后，保持向听改善的最佳牌形。按未见张数加权，未核对下一步的番数和放炮风险。</small>
        </details>
      </>}
      <details>
        <summary>查看复合牌型和拆法</summary>
        {plan.blocks.map(b => <div key={b.tiles.join()}>
          <b>{b.tiles.map(tileName).join('')}</b>{b.melds > 0 && ' · 已成 ' + b.melds + ' 组'}
          {b.links.map(l => <div key={l.tiles.join()}>
            {l.used ? '采用' : '备选'} · {l.tiles.map(tileName).join('')} {names[l.kind]} · {l.unseen} 张
          </div>)}
        </div>)}
        {!plan.blocks.length && <div>没有相连的普通牌或对子</div>}
        <small>门子只看普通实牌，同一张牌不能重复使用。整手进张另计癞子。未见张数包含他家暗牌。</small>
      </details>
    </div>
  )
}

function WuhanPlan({ current, rows }: { current: Candidate; rows: Candidate[] }) {
  const plan = current.wuhan
  if (!plan) return null
  const t = plan.thresholds
  const compared = [...new Set(rows.flatMap(c => c.estimate && c.wuhan ? [routes[c.wuhan.route]] : []))]
  const payments = seats.filter(s => t.hard_draw[s] != null)
  const changes = Object.entries({
    牌效: plan.efficiency?.adjustment ?? 0,
    大和: plan.big_hand?.adjustment ?? 0, 开口: plan.opening_adjustment, 够番: plan.fan_adjustment, 赔付: plan.exposure_adjustment, 杠癞: plan.lai_adjustment,
  }).filter(([, n]) => n !== 0).map(([k, n]) => k + ' ' + signed(n))
  const sources = (list: Seat[]) => list.map(wind).join('、') || '无'
  return (
    <div className="tactics wuhan-plan">
      <strong>{routes[plan.route]} · 小和番数估算</strong>
      {compared.length > 1 && <div>已模拟 · {compared.join('、')}</div>}
      <div>硬自摸{t.six_gap ? '差 ' + t.six_gap + ' 番起和' : '够六番'}，{t.gold_gap ? '距金顶差 ' + t.gold_gap + ' 番' : '够金顶'}</div>
      {!current.facts?.openings && <div>仍需开口</div>}
      {plan.pi_left > 0 && <div>还需处理 {plan.pi_left} 张皮子</div>}
      {plan.lai_left > 1 && <div>仍有 {plan.lai_left} 张癞子，暂不能小和</div>}
      {seats.map(s => {
        const change = plan.exposure[s]
        return change && <div key={s}>若{wind(s)}家硬自摸小和，我的赔付 {change.before} → {change.after} 分</div>
      })}
      <details onToggle={(event) => {
        if (event.currentTarget.open) event.currentTarget.closest('.advice')?.scrollIntoView({ block: 'start' })
      }}>
        <summary>逐家番数与初筛评分</summary>
        <div>自摸（硬 / 软）</div>
        <div>{payments.map(s => wind(s) + '家 ' + t.hard_draw[s] + ' / ' + t.soft_draw[s]).join('，')}</div>
        <div>点炮够番 · 硬和 {sources(t.hard_discard_sources)}，软和 {sources(t.soft_discard_sources)}</div>
        <div>L3 评分 {current.score} → 初筛 {plan.priority}</div>
        {changes.length > 0 && <div>{changes.join('，')}</div>}
        <small>假定普通小和，按公开番数和倍率估算，未计承包。能否和牌请看实际听张。</small>
      </details>
    </div>
  )
}

function Simulation({ search, current, version, seat }: { seat: Seat; version: keyof typeof rolloutNames; search: NonNullable<Evaluation['search']>; current: Candidate }) {
  if (search.fallback) {
    return <p>{search.fallback === 'step_limit' ? '部分模拟尚未终局' : '局面信息不足'}，沿用 L3 建议。</p>
  }
  if (search.candidates === 1) return <p>履行推金和下雨义务后仅剩一个候选，跳过模拟。</p>
  const base = search.v4_baseline ? '牌效初选' : search.v3_baseline ? '大和路线初选' : search.l3_baseline ? '武汉策略初选' : 'L3 首选'
  const estimate = current.estimate
  const forecast = estimate?.forecast
  const defense = search.defense
  const review = search.stability
  const changed = search.leader && describe(search.leader) !== describe(search.baseline)
  return (
    <div className="simulation">
      <strong>{search.candidates} 个动作 · {search.complete_samples} 组配对模拟</strong>
      <div>模拟打法 · {search.personal ? personalName(version) : rolloutNames[version === 4 && !search.wind ? 3 : version]}</div>
      {search.v4_baseline ? <div>v4 初选{describe(search.v4_baseline)} · v5 初选{describe(search.baseline)}</div>
        : search.v3_baseline ? <div>v3 初选{describe(search.v3_baseline)} · v4 初选{describe(search.baseline)}</div>
        : search.l3_baseline && <div>L3 {describe(search.l3_baseline)} · 初选{describe(search.baseline)}</div>}
      {review && <div className="stability">
        上限 {review.limit} 组 · 首批 {review.pilot_samples} 组
        {review.confirmation_samples ? ' · 后批 ' + review.confirmation_samples + ' 组' : '，' + base + '未落后，提前结束。'}
        {review.net && <Review check={review.net} goal="净分差" />}
        {review.placement && <Review check={review.placement} goal="名次提升" />}
      </div>}
      {defense?.changed && <div>攻防复核从{describe(defense.before)}改为<b>{describe(defense.selected)}</b>。</div>}
      {forecast && <div className="forecast">
        <div>本张点炮风险 <b>{riskPercent(forecast.deal_in)}</b></div>
        <div>预计点炮损失 {forecast.expected_loss < 0.01 ? '低于 0.01' : forecast.expected_loss.toFixed(2)} 分</div>
        <div>本副预测净分 <b>{signed(forecast.mean_net)}</b></div>
        <small>模拟中本张点炮 {forecast.immediate_hits} 次。预测结合可见牌与模拟，已扣除本张风险，不含连庄续副。</small>
      </div>}
      {search.wind && <Placement context={search.wind} seat={seat} current={current} />}
      <Inference signals={search.inference} />
      <PersonalModels players={search.personal} />
      <OpponentModels mixes={search.opponents} />
      {estimate ? (
        <>
          {search.repeat_simulations !== undefined && (
            <div>本副 {signed(estimate.repeat?.mean_current ?? estimate.mean_net)} · 连庄贡献 {signed(estimate.repeat?.mean_extra ?? 0)}
              <small>庄家和牌率 {((estimate.repeat?.rate ?? 0) * 100).toFixed(1)}%，连庄时多模拟一副。</small>
            </div>
          )}
          <div>{forecast && '模拟'}平均净分 <b>{signed(estimate.mean_net)}</b> · 净分排名 {estimate.rank}</div>
          {estimate.ci95 && <div>95% 区间 {interval(estimate.ci95)}</div>}
          <div>{forecast && '整副模拟'}和牌 {(estimate.attack.hu.rate * 100).toFixed(1)}% · 点炮 {(estimate.defense.dian_pao.rate * 100).toFixed(1)}%</div>
        </>
      ) : <div>此动作未入选模拟，以下为 L3 分析。</div>}
      {!search.wind && search.leader && search.compared_to && search.ci95 && (
        <small>
          {describe(search.leader)} 相对 {describe(search.compared_to)} 的净分差区间为 {interval(search.ci95)}。
          {defense?.changed ? '区间仅反映原始模拟，另按攻防风险调整了建议。' : review?.net && review.net.outcome !== 'confirmed' ? '复核后保留' + base + '。'
            : search.evidence === 'insufficient'
            ? (changed ? '优势不明确，保留' + base + '。' : '尚不能确认稳定优势。')
            : (changed ? '本次模拟支持调整' + base + '。' : '模拟与' + base + '一致。')}
        </small>
      )}
    </div>
  )
}

export function Advice({ data, code, level }: { data: Analysis; code?: string; level: 2 | 3 | 4 | 5 }) {
  const [preview, show] = useState<Candidate>()
  const advice = level === 5 ? data.advice_l5 : level === 4 ? data.advice_l4 : level === 3 ? data.advice_l3 : data.advice
  const simulated = !!advice?.search && advice.search.candidates > 1 && !advice.search.fallback
  const rows = [...(advice?.candidates ?? [])].sort((a, b) => {
    if (level >= 4) {
      const order = b.probability - a.probability
        || (a.estimate?.wind?.projected_rank ?? 99) - (b.estimate?.wind?.projected_rank ?? 99)
        || (a.estimate?.rank ?? 99) - (b.estimate?.rank ?? 99)
      if (order) return order
    }
    return (b.wuhan?.priority ?? b.score ?? b.probability) - (a.wuhan?.priority ?? a.score ?? a.probability)
  })
  const best = rows[0]
  const selected = code && rows.find(({ action: a }) =>
    a.tile === code && (a.type === 'discard' || (a.type === 'dan_gang' && !a.replace)),
  )
  const current = preview ?? (selected || best)
  const facts = current?.facts ?? data.progress
  const why = current && explanation(current, best, rows[1])
  return (
    <section className="advice">
      {best ? (
        <div className="advice-head">
          <Bot />
          L{level} 建议
          <strong>{describe(best.action)}</strong>
        </div>
      ) : <h3>当前手牌</h3>}
      {current && current !== best && <div className="preview">对比 · {describe(current.action)}</div>}
      {current?.wuhan?.efficiency && !advice?.search?.fallback &&
        <EfficiencyPlan plan={current.wuhan.efficiency} rows={rows} />}
      {current?.wuhan?.big_hand && !advice?.search?.fallback &&
        <BigHandPlan plan={current.wuhan.big_hand} rows={rows} current={current} />}
      {current?.wuhan && !advice?.search?.fallback && <WuhanPlan current={current} rows={rows} />}
      {advice?.search && <Simulation seat={advice.seat} search={advice.search} current={current} version={advice.profile.version} />}
      {current?.facts && (
        <small>{current.facts.replacement ? '补牌前' : current.facts.follow_up ? '后续出牌后' : current.action.type === 'pass' ? '过牌后' : '出牌后'}</small>
      )}
      <ProgressLine facts={facts} />
      {why && <p>{why}。</p>}
      {facts.tactics && <Tactics plan={facts.tactics} />}
      {!!facts.improvements?.length && (
        <div className="improvements" aria-label="未见进张明细">
          {facts.improvements.map(({ tile, unseen }) => (
            <span key={tile} title={tileName(tile) + ' · 未见 ' + unseen + ' 张'}>
              <Tile code={tile} />{unseen}
            </span>
          ))}
        </div>
      )}
      {rows.length > 1 && best.score != null && (
        <details className="compare-actions">
          <summary>比较全部 {rows.length} 个动作</summary>
          <div><span>动作</span><span>向听</span><span>进张</span><span>{advice?.search?.wind ? '预计名次' : simulated ? '均分' : '评分'}</span></div>
          {rows.map((c, i) => (
            <button
              key={i}
              type="button"
              aria-pressed={current === c}
              onClick={(event) => {
                show(c)
                event.currentTarget.closest('.advice')?.scrollIntoView({ block: 'start' })
              }}
            >
              <span>{describe(c.action)}</span>
              <span>{c.facts?.shanten}</span>
              <span>{c.facts?.unseen_total}</span>
              <span>{c.estimate?.wind ? c.estimate.wind.projected_rank.toFixed(2) : simulated ? (c.estimate ? signed(c.estimate.mean_net) : '—') : c.score}</span>
            </button>
          ))}
          <p>点击预览，不会出牌。{advice?.search?.wind ? '建议动作置顶，预计名次越小越好。横线表示未参与模拟。' : simulated ? '建议动作置顶，均分含本次模拟的全部净分。横线表示未参与模拟。' : '评分仅用于比较本次选择。未见牌包含他家暗牌，补牌按未见张数估算。'}</p>
        </details>
      )}
    </section>
  )
}
