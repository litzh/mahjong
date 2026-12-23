// node examples/arena-report.mjs < arena.jsonl > arena.html
// 生成不依赖网络或浏览器脚本的报告。展开分歧后可下载单独的 study 请求。
import { createInterface } from 'node:readline'

const escape = value => String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
const fmt = n => n == null ? '—' : n.toFixed(2)
const signed = n => n > 0 ? '+' + fmt(n) : fmt(n)
const points = q => q.num / q.den
const rate = stat => `${stat.count}（${(stat.rate * 100).toFixed(1)}%）`
const arms = ['candidate', 'baseline']

function profile(p, known = false) {
  const count = { none: '忽略弃牌', recent: '近期弃牌', approximate: '近似计牌', exact: '准确计牌' }
  const memory = p.perception ? count[p.perception.discard_count] : '完整感知'
  const budget = p.budget ? ` · ${p.budget.candidates} 候选 × ${p.version >= 7 ? '最多 ' : ''}${p.budget.samples} 组 × ${p.budget.max_steps} 步` : ''
  const names = ['','基础随机','牌形攻防','持牌推断','统一攻防与比赛名次',known ? '已知等级（离线）' : '分家估计','分家模拟与行为校准','分批复核与强手风险检查','全求人新规重训与分批复核']
  const model = p.level === 4 ? ` v${p.version} ${names[p.version] ?? ''}` : ''
  return `L${p.level}${model} · ${memory}${budget}`
}

function download(name, label, requests) {
  const data = requests.map(q => JSON.stringify({ v: 1, ...q }) + '\n').join('')
  const href = 'data:application/x-ndjson;base64,' + Buffer.from(data).toString('base64')
  return `<a download="${name.replace(/[^a-zA-Z0-9-]/g, '-')}.jsonl" href="${href}">${label}</a>`
}

function example(report) {
  const { seeds, records, config, experiment_id } = report
  const hand = (p, arm) => p[arm].rounds?.[(p.first_difference?.hand ?? 1) - 1] ?? p[arm]
  const saved = seeds.flatMap(g => g.pairs
    .filter(p => records[hand(p, 'candidate').id] && records[hand(p, 'baseline').id])
    .map(pair => ({ group: g, pair })))
  if (!saved.length) return ''
  const { group, pair: p } = saved.sort((a, b) => Math.abs(points(b.pair.delta)) - Math.abs(points(a.pair.delta)))[0]
  const diff = p.first_difference
  const links = arms.map((arm, i) => download(experiment_id + '-' + arm, ['候选牌谱', '基线牌谱'][i], [
    { id: 'load', method: 'replay.load', params: { game_id: 'sample', record: records[hand(p, arm).id] } },
  ]))
  const reference = arm => config.known_levels && arm === 'candidate'
  if (diff) {
    links.push(download(experiment_id + '-compare', '复算首次分歧', [
      { id: 'load', method: 'replay.load', params: {
        game_id: 'sample', record: records[hand(p, 'candidate').id], until_rev: diff.rev,
      } },
      ...arms.map(arm => ({ id: arm, method: reference(arm) ? 'arena.decide' : 'ai.decide', params: {
        opponents: reference(arm) ? config.opponents : undefined,
        game_id: 'sample', seat: p.target, expect_rev: diff.rev,
        profile: config[arm], bot_seed: diff.bot_seed ?? config.bot_seed, wind: arm === 'baseline' ? diff.baseline_wind ?? diff.wind : diff.wind, explain: true,
      } })),
    ]))
  }
  const which = p.candidate.rounds ? `第 ${escape(diff?.hand ?? 1)} 副 · ` : ''
  const scores = diff?.wind
    ? `<p>当时还剩 ${16 - diff.wind.rotations} 庄，含当前庄。四家积分为 ${Object.entries(diff.wind.scores).map(([s, q]) => escape(s) + ' ' + signed(points(q))).join('，')}。</p>`
    : ''
  const detail = diff ? `${which}在 rev ${escape(diff.rev)} 时，候选选择 <code>${escape(JSON.stringify(diff.candidate))}</code>，基线选择 <code>${escape(JSON.stringify(diff.baseline))}</code>` : '两边的选择完全相同'
  return `<details><summary>最大绝对分差 · 种子 ${escape(group.wall_seed)} / ${escape(p.target)} 家 · ${signed(points(p.delta))} 分</summary>
    <p>${detail}。</p>${scores}
    <p>将任一下载文件单独输入 <code>wuhan-mahjong study</code>。${p.candidate.rounds ? `牌谱只包含${diff ? '首次分歧所在副' : '首副'}，分差按整风计算。` : '整副分差还受后续行动影响。'}</p>
    <div class="links">${links.join('')}</div></details>`
}

function table(headers, rows) {
  const cells = (tag, data) => data.map(v => `<${tag}>${escape(v)}</${tag}>`).join('')
  return `<div class="scroll"><table><thead><tr>${cells('th', headers)}</tr></thead>
    <tbody>${rows.map(r => `<tr>${cells('td', r)}</tr>`).join('')}</tbody></table></div>`
}

// 只比较使用相同模拟预算和感知的 L4。按副和按风分别定标，中心竖线为零。
function retrainingChart(rows, unit) {
  const extent = Math.max(1, ...rows.flatMap(({ s }) => s.paired.ci95.map(Math.abs)))
  const x = value => 88 + 82 * value / extent
  const body = rows.map(({ c, s }) => {
    const { mean_delta: delta, ci95: [lo, hi] } = s.paired
    const color = lo > 0 ? '#00654b' : hi < 0 ? '#a03a1f' : '#526e83'
    const line = '<svg aria-hidden="true" width="176" height="24" style="vertical-align:middle">' +
      '<path d="M88 0V24" stroke="#809995" stroke-dasharray="3 2"/>' +
      `<path d="M${x(lo)} 12H${x(hi)}" stroke="${color}" stroke-width="3"/>` +
      `<circle cx="${x(delta)}" cy="12" r="5" fill="${color}"/></svg>`
    const net = a => fmt(a.wind?.mean_net ?? a.mean_net)
    const label = c.opponents.map(p => 'L' + p.level).join(' / ')
    return `<tr><td>${escape(label)}</td><td>${escape(c.wall_seeds[0])}</td><td>${s.pairs}</td>` +
      `<td>${net(s.candidate)}</td><td>v${c.baseline.version} · ${net(s.baseline)}</td>` +
      `<td><b>${signed(delta)}</b></td><td>${line}</td><td>[${signed(lo)}, ${signed(hi)}]</td></tr>`
  })
  return `<h3>每${unit}净分</h3><div class="scroll"><table><thead><tr><th>对手</th><th>首种子</th><th>配对</th><th>v8</th><th>对照</th><th>分差</th><th><span style="display:inline-block;width:176px;text-align:center;font-size:inherit">← 下降　0　提升 →</span></th><th>95% 区间</th></tr></thead><tbody>${body.join('')}</tbody></table></div>`
}

function placementBreakdown(r) {
  const pairs = r.seeds.flatMap(g => g.pairs)
  const wins = pairs.filter(p => p.candidate.rank < p.baseline.rank).length
  const ties = pairs.filter(p => p.candidate.rank === p.baseline.rank).length
  const counts = arms.map(arm => {
    const circles = Array.from({ length: 4 }, () => ({ changed: 0, total: 0 }))
    for (const pair of pairs) {
      let turns = 0
      for (const hand of pair[arm].rounds) {
        const circle = circles[Math.floor(turns / 4)]
        circle.changed += hand.search?.placement_changes ?? 0
        circle.total += hand.search?.placement_evaluations ?? 0
        if (!r.config.rules.dealer_continues || hand.deal.dealer !== hand.winner) turns++
      }
    }
    return circles
  })
  if (!counts.some(arm => arm.some(c => c.total))) return ''
  const rows = counts[0].map((_, i) => [i + 1, ...counts.map(arm => {
    const { changed, total } = arm[i]
    return total ? changed + ' / ' + total + '（' + fmt(100 * changed / total) + '%）' : '—'
  })])
  return `<p>候选名次更好 ${wins} 场，相同 ${ties} 场，更差 ${pairs.length - wins - ties} 场。</p>
    <details><summary>按圈查看名次对出牌的影响</summary>
      <p>每圈交庄四次。分母为目标座位完成名次评价的次数，分子为据此改变原净分建议的次数。</p>
      ${table(['圈', '候选改选 / 评估', '基线改选 / 评估'], rows)}</details>`
}

function results(r) {
  const { summary: s, config, seeds } = r
  const { paired: p, quality: q } = s
  if (!seeds.length) return '<p>没有完整种子组，无法汇总。</p>'
  const interval = p.ci95 ? p.ci95.map(signed).join(' 至 ') : '未计算'
  const evidence = { positive_interval: '区间为正', negative_interval: '区间为负', insufficient: '证据不足' }
  const control = r.status === 'ok' && !config.known_levels && !config.baseline_current_hand_only && JSON.stringify(config.candidate) === JSON.stringify(config.baseline)
  const metrics = arms.map((arm, i) => {
    const a = s[arm], t = r.timing?.[arm]?.turn
    return [
      i ? '基线' : '候选', fmt(a.mean_net), fmt(a.dealer.mean_net), fmt(a.non_dealer.mean_net),
      rate(a.attack.hu), rate(a.defense.dian_pao), rate(a.progress.first_live_wait.reached),
      t ? fmt(t.median_us) + ' / ' + fmt(t.p95_us) : '—',
    ]
  })
  const wind = config.match_mode === 'one_wind'
  const windTable = wind ? table(
    ['目标位', '场数', '总副数', '连庄次数', '净分 / 风', '平均名次', '第一名（含并列）', '独占第一', '连金', '反金', '按名次改选 / 评估'],
    arms.map((arm, i) => {
      const { games, wind: w } = s[arm]
      return [i ? '基线' : '候选', w.matches, games, w.repeats, fmt(w.mean_net), fmt(w.mean_rank),
        rate({ count: w.ranks[0], rate: w.first_rate }), w.sole_first, w.lian_jin, w.fan_jin, w.placement_evaluations ? w.placement_changes + ' / ' + w.placement_evaluations : '—']
    })) : ''
  const rows = seeds.map(g => [g.wall_seed, g.dealer, signed(g.mean_delta), ...g.pairs.map(pair => signed(points(pair.delta)))])
  const rankRows = wind ? seeds.flatMap(g => g.pairs.map(pair => {
    const { target, candidate: a, baseline: b, first_difference: diff } = pair
    return [g.wall_seed, target, a.rank, b.rank, b.rank - a.rank, signed(points(pair.delta)),
      a.rounds.length + ' / ' + b.rounds.length, diff ? '第 ' + diff.hand + ' 副 · ' + diff.rev + ' 步' : '—']
  })) : []
  return `<div class="metrics"><div>配对净分差 / ${wind ? '风' : '副'}<strong>${signed(p.mean_delta)}</strong></div>
    <div>95% 区间 · ${control ? '自身对照一致' : escape(evidence[p.evidence])}<strong>${interval}</strong></div>
    <div>出现动作分歧的配对<strong>${escape(q.diverging_pairs)} / ${escape(s.pairs)}</strong></div></div>
    <p>对手依次为 ${escape(config.opponents.map(p => profile(p)).join('、'))}。完成 ${escape(seeds.length)} 组，共 ${wind ? escape(s.matches) + ' 场一风比赛，' : ''}${escape(s.games)} 副。</p>
    ${wind ? `<p>每风交庄 16 次。${config.rules.dealer_continues ? '庄家和牌连庄，连庄次数为全桌合计。' : '每副轮庄。'}连金和反金只统计目标位。</p>` : ''}
    ${p.mean_rank_gain != null ? `<p>平均名次提升 <b>${signed(p.mean_rank_gain)}</b>，95% 区间 ${p.rank_ci95?.map(signed).join(' 至 ') ?? '未计算'}。按基线名次减候选名次计算，正值表示候选排名更靠前。</p>` : ''}
    ${windTable}
    ${wind ? placementBreakdown(r) : ''}
    ${table(['目标位', '净分 / 副', '庄家', '闲家', '和牌', '点炮', '有效听牌', '行牌中位 / P95 (μs)'], metrics)}
    <p>已核对 ${escape(q.verified_replays)} 份回放，共 ${escape(q.decisions)} 次决策。模拟 ${escape(q.simulations)} 条分支，回退 ${escape(q.fallbacks)} 次。非法动作 ${escape(q.illegal_actions)} 次，未完成 ${escape(q.unfinished)} 副，回放差异 ${escape(q.replay_mismatches)} 副。</p>
    ${example(r)}
    ${wind ? `<details><summary>逐场查看名次与首次分歧</summary>${table(['种子', '目标', '候选名次', '基线名次', '名次提升', '净分差', '候选 / 基线副数', '分歧前版本'], rankRows)}</details>` : ''}
    <details><summary>按种子和座位查看净分差</summary>${table(['种子', '庄家', '平均', 'A', 'B', 'C', 'D'], rows)}</details>`
}

function section({ id, error, result: r }) {
  if (error) return `<article><h2>${escape(id)} · 请求失败</h2><pre>${escape(JSON.stringify(error))}</pre></article>`
  const { experiment_id, config, failures } = r
  const rerun = download(experiment_id + '-run', '下载复跑请求', [{ id, method: 'arena.run', params: config }])
  const details = JSON.stringify({ versions: r.versions, config, summary: r.summary, timing: r.timing }, null, 2)
  return `<article><small>${escape(id)}　/　${escape(experiment_id)}</small>
    <h2>${escape(profile(config.candidate, config.known_levels))} <span>对比</span> ${escape(profile(config.baseline))}${config.baseline_current_hand_only ? '（只看本副）' : ''}</h2>
    ${config.baseline_current_hand_only ? '<p>两侧均使用相同的 v6 策略和预算。只有基线的目标座位不读取已经结束的各副的行为摘要，积分与庄位仍照常更新。</p>' : ''}
    ${failures.length ? `<details open><summary class="error">${failures.length} 组失败，已排除整组</summary><pre>${escape(JSON.stringify(failures, null, 2))}</pre></details>` : ''}
    ${results(r)}
    <details><summary>实验配置、完整统计与耗时</summary><p>${rerun}</p><pre>${escape(details)}</pre></details></article>`
}

console.log(`<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>武汉麻将 · AI 配对评测</title><style>
*{box-sizing:border-box}body{margin:0 auto;padding:42px 20px;max-width:1090px;background:#f3f5f2;color:#173d38;font:15px/1.65 system-ui,sans-serif;font-variant-numeric:tabular-nums}
h1,h2,p{margin:0 0 14px}h2{margin-top:4px;font-size:22px}p,span,small{color:#536b67}span{font-size:.75em;font-weight:400}
article{margin:24px 0;padding:28px;background:white;border:1px solid #dbe2dd;border-radius:14px}
.metrics{display:flex;flex-wrap:wrap;gap:14px 8%;background:#eef6f1;padding:18px;margin-bottom:18px;border-radius:10px;font-size:13px}
strong{display:block;font-size:23px;color:#00654b}.error{color:#a03a1f}.scroll{overflow:auto;margin-bottom:14px}
table{width:100%;font-size:14px;text-align:right;white-space:nowrap;border-collapse:collapse}td,th{padding:10px 8px;border-bottom:1px solid #e5ebe8}
th{font-weight:500;background:#f6f8f6}td:first-child,th:first-child{text-align:left}tr:hover{background:#f5faf8}
details{border-top:1px solid #dbe2dd}summary{padding:12px 0;cursor:pointer;font-weight:600}
pre{overflow:auto;max-height:480px;background:#f6f8f6;padding:16px}code{overflow-wrap:anywhere}a{color:#00654b}
.links{display:flex;gap:20px;flex-wrap:wrap;margin-bottom:18px}@media(max-width:640px){article{padding:16px}body{padding:24px 12px}h2{font-size:18px}}
</style><body><h1>武汉麻将 · AI 配对评测</h1>
<p>各项得分均取目标座位。分差为候选减基线，每个牌墙种子轮换四个座位，按种子整组抽样。小样本仅供调试。</p>
<p>标题简写了弃牌统计方式。展开实验配置可核对每家的弃牌归属、副露来源和牌墙感知设置。</p>`)
// 每行独立统计。同一张牌墙在多项实验中反复使用，不能把多行当作独立样本合并。
const sections = []
const comparisons = []
const reviews = []
const retrained = []
const modelGroups = new Map()
const calibrated = new Map()
const short = (p, known = false) => p.level === 4
  ? `L4 v${p.version}${known ? ' 已知等级' : p.version === 8 ? ' 新规重训' : p.version === 7 ? ' 稳定模拟' : p.version === 6 ? ' 行为校准' : p.version === 5 ? ' 分家估计' : p.version === 4 ? ' 统一攻防' : ''} · ${p.version >= 7 ? '最多 ' : ''}${p.budget.samples} 组`
  : 'L' + p.level
for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue
  const response = JSON.parse(line)
  sections.push(section(response))
  if (response.result?.status !== 'ok') continue
  const { config: c, summary: s, timing } = response.result
  if (c.candidate.version === 8 && [4, 7].includes(c.baseline.version) && s.paired.ci95 &&
      JSON.stringify({ ...c.candidate, version: c.baseline.version }) === JSON.stringify(c.baseline)) {
    retrained.push({ c, s })
  }
  // 只将配置和版本匹配、共用同一 v4 基线的两行并排展示。
  if (c.candidate.version === 5 && c.baseline.version === 4 && c.match_mode !== 'one_wind') {
    const { known_levels, timing: ignoredTiming, workers, records, ...setup } = c
    const key = JSON.stringify([response.result.versions, setup])
    if (!modelGroups.has(key)) modelGroups.set(key, { setup })
    modelGroups.get(key)[known_levels ? 'known' : 'estimated'] = s
  }
  if (c.candidate.version === 6) {
    const { baseline, baseline_current_hand_only, timing: ignoredTiming, workers, records, ...setup } = c
    const key = JSON.stringify([response.result.versions, setup])
    if (!calibrated.has(key)) calibrated.set(key, { setup })
    const group = calibrated.get(key)
    if (baseline_current_hand_only) group.noHistory = s
    else if (baseline.version === 4 || baseline.version === 5) group[baseline.version] = s
  }
  for (const arm of arms) {
    const v = s[arm].stability
    if (!v) continue
    reviews.push([
      response.id, arm === 'candidate' ? '候选' : '基线', v.searches, v.early_stops,
      v.samples + ' / ' + v.sample_limit, fmt(100 * (1 - v.samples / v.sample_limit)) + '%',
      v.blocked + ' / ' + v.proposals, v.defense_blocks + ' / ' + v.risk_checks, v.changes,
    ])
  }
  const turn = timing?.candidate?.turn
  comparisons.push([
    response.id, c.match_mode === 'one_wind' ? '每风' : '每副', short(c.candidate, c.known_levels), short(c.baseline) + (c.baseline_current_hand_only ? '（只看本副）' : ''), c.opponents.map(p => short(p)).join(' / '),
    s.pairs, signed(s.candidate.wind?.mean_net ?? s.candidate.mean_net), signed(s.baseline.wind?.mean_net ?? s.baseline.mean_net), signed(s.paired.mean_delta), s.paired.ci95?.map(signed).join(' 至 ') ?? '—',
    turn ? fmt(turn.median_us / 1000) + ' / ' + fmt(turn.p95_us / 1000) : '—',
  ])
}
if (retrained.length) {
  console.log('<article><h2>新规重训后的实战净分</h2><p>v8 沿用 v7 的模拟预算与分批复核方法，重训了对手识别和打法分配。与 v7 的分差衡量重训效果。与默认 v4 的分差还包含模拟及决策方法的变化。</p>')
  for (const wind of [false, true]) {
    const rows = retrained.filter(({ c }) => (c.match_mode === 'one_wind') === wind)
      .sort((a, b) => b.c.baseline.version - a.c.baseline.version)
    if (rows.length) console.log(retrainingChart(rows, wind ? '风' : '副'))
  }
  console.log('<p>圆点表示配对平均分差。横线为按牌墙整组重采样的 95% 区间，覆盖零时仍无法确定收益方向。各行单独计算，重复使用的牌墙不计作新增样本。</p></article>')
}
if (reviews.length) {
  console.log('<article><h2>分批复核与模拟开销</h2><p>先用半数样本检查 L3 首选，只有需要比较其他动作、样本过少或涉及连庄才用满预算。组数只统计目标位成功完成的搜索，续副另计。</p>')
  console.log(table(['实验', '目标位', '搜索', '提前结束', '实用组数 / 上限', '节省', '未通过 / 改选提议', '防守否决 / 风险上升', '最终偏离 L3'], reviews))
  console.log('<p>净分和名次分别计提议。未通过复核的动作无法据此判定为错误。同一配置更换基线会重复使用相同的候选决策，不能累计。</p></article>')
}
const hands = []
const winds = []
for (const { setup, 4: v4, 5: v5, noHistory } of calibrated.values()) {
  const names = setup.opponents.map(p => 'L' + p.level).join(' / ')
  if (setup.match_mode !== 'one_wind') {
    if (!v4 || !v5 || v4.candidate.mean_net !== v5.candidate.mean_net) continue
    const vs = s => signed(s.paired.mean_delta) + (s.paired.ci95 ? ' [' + s.paired.ci95.map(signed).join(', ') + ']' : '')
    hands.push([names, v4.pairs, signed(v4.baseline.mean_net), signed(v5.baseline.mean_net),
      signed(v4.candidate.mean_net), vs(v4), vs(v5)])
    continue
  }
  for (const [label, s] of [['v4', v4], ['v5', v5], ['v6 只看本副', noHistory]]) {
    if (!s) continue
    const a = s.candidate.wind, b = s.baseline.wind
    const gain = signed(s.paired.mean_rank_gain)
    const interval = s.paired.rank_ci95?.map(signed).join(', ')
    winds.push([names, label, s.pairs, signed(a.mean_net), signed(b.mean_net), fmt(a.mean_rank),
      fmt(b.mean_rank), gain + (interval ? ' [' + interval + ']' : '')])
  }
}
if (hands.length || winds.length) {
  console.log('<article><h2>v6 行为校准与实战收益</h2><p>v4 统一模拟对手的攻防。v5 从牌河前三张估计打法。v6 结合牌河前七张和副露，在一风赛中还参考已经结束的各副。分差均为 v6 减基线。</p>')
  if (hands.length) console.log(table(['对手', '每组配对', 'v4 分/副', 'v5 分/副', 'v6 分/副', '对 v4 分差 [95% 区间]', '对 v5 分差 [95% 区间]'], hands))
  if (winds.length) {
    console.log('<h3>一风赛</h3><p>平均名次越小越好。名次提升用基线名次减 v6 名次。相同设置共用 v6 牌局，配对数不能累加。</p>')
    console.log(table(['对手','基线','配对','v6 分/风','基线分/风','v6 名次','基线名次','名次提升 [95% 区间]'], winds))
  }
  console.log('</article>')
}
const models = []
for (const { setup, estimated, known } of modelGroups.values()) {
  if (!known || !estimated || estimated.baseline.mean_net !== known.baseline.mean_net) continue
  const vs = s => signed(s.paired.mean_delta) + (s.paired.ci95 ? ' [' + s.paired.ci95.map(signed).join(', ') + ']' : '')
  models.push([
    setup.opponents.map(p => 'L' + p.level).join(' / '), setup.wall_seeds[0], estimated.pairs,
    signed(estimated.baseline.mean_net), signed(estimated.candidate.mean_net), signed(known.candidate.mean_net),
    vs(estimated), vs(known),
  ])
}
if (models.length) {
  console.log('<article><h2>三种模拟打法的每副净分</h2><p>统一攻防为 v4 基线。v5 根据本副可见弃牌估计各家打法。已知等级只供离线对照，仍用轻量模型续局。</p>')
  console.log(table(['对手', '首种子', '每组配对', '统一攻防', '分家估计', '已知等级', '估计减统一 [95% 区间]', '已知减统一 [95% 区间]'], models))
  console.log('<p>同一行的两项实验共用基线。每项只计算一次分差，均分与分差分别四舍五入。下方可下载原始配置、代表牌谱和分歧复算请求。</p></article>')
}
if (comparisons.length > 1) {
  console.log('<article><h2>完整实验对照</h2><p>每行单独计算区间。不同实验可能共用种子与牌局，不能直接合并样本量。</p>')
  console.log(table(['实验', '单位', '候选', '基线', '三名对手', '配对数', '候选均分', '基线均分', '平均分差', '95% 区间', '候选行牌中位 / P95 (ms)'], comparisons))
  console.log('</article>')
}
for (const html of sections) console.log(html)
console.log('</body></html>')
