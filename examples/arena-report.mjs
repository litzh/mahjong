// node examples/arena-report.mjs < arena.jsonl > arena.html
// 生成不依赖网络或浏览器脚本的报告。展开分歧后可下载单独的 study 请求。
import { createInterface } from 'node:readline'

const escape = value => String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
const fmt = n => n == null ? '—' : n.toFixed(2)
const signed = n => n > 0 ? '+' + fmt(n) : fmt(n)
const points = q => q.num / q.den
const effect = ({ mean_delta, ci95 }, scale = 1) =>
  signed(mean_delta * scale) + (ci95 ? ' [' + ci95.map(x => signed(x * scale)).join(', ') + ']' : '')
const rate = stat => `${stat.count}（${(stat.rate * 100).toFixed(1)}%）`
const arms = ['candidate', 'baseline']

const styleName = p => ({ balanced: '均衡', aggressive: '进攻', defensive: '防守', big_hand: '做大牌' })[p.style] ?? '均衡'
const styleLabel = p => p.style && p.style !== 'balanced' ? ' · ' + styleName(p) : ''
const modelName = p => ({ 1: '个人打法', 2: '风格估计', 3: '武汉策略', 4: '大和路线' })[p.version] ?? ''
function profile(p, known = false) {
  const count = { none: '忽略弃牌', recent: '近期弃牌', approximate: '近似计牌', exact: '准确计牌' }
  const memory = p.perception ? count[p.perception.discard_count] : '完整感知'
  const budget = p.budget ? ` · ${p.budget.candidates} 候选 × ${p.level === 5 || p.version >= 7 ? '最多 ' : ''}${p.budget.samples} 组 × ${p.budget.max_steps} 步` : ''
  const names = ['','基础随机','牌形攻防','持牌推断','统一攻防与比赛名次',known ? '已知等级（离线）' : '分家估计','分家模拟与行为校准','分批复核与强手风险检查','全求人新规重训与分批复核','攻防评估与即时点炮预测']
  const model = p.level === 5 ? ` v${p.version} ${modelName(p)}` : p.level === 4 ? ` v${p.version} ${names[p.version] ?? ''}` : ''
  return `L${p.level}${model}${styleLabel(p)} · ${memory}${budget}`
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

// 只比较使用相同模拟预算和感知的策略。按副和按风分别定标，中心竖线为零。
function comparisonChart(rows, unit) {
  const name = p => `L${p.level} v${p.version}${styleLabel(p)}`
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
    const label = c.opponents.map(p => 'L' + p.level + styleLabel(p)).join(' / ')
    return `<tr><td>${escape(label)}</td><td>${escape(c.wall_seeds[0])}</td><td>${s.pairs}</td>` +
      `<td>${net(s.candidate)}</td><td>${escape(name(c.baseline) + historyLabel(c))} · ${net(s.baseline)}</td>` +
      `<td><b>${signed(delta)}</b></td><td>${line}</td><td>[${signed(lo)}, ${signed(hi)}]</td></tr>`
  })
  return `<h3>每${unit}净分</h3><div class="scroll"><table><thead><tr><th>对手</th><th>首种子</th><th>配对</th><th>${escape(name(rows[0].c.candidate))}</th><th>对照</th><th>分差</th><th><span style="display:inline-block;width:176px;text-align:center;font-size:inherit">← 下降　0　提升 →</span></th><th>95% 区间</th></tr></thead><tbody>${body.join('')}</tbody></table></div>`
}

// 首次分歧前两边牌局一致。普通舍牌后一次响应即结束，才计作本张点炮。
function firstDiscard(r) {
  const pairs = r.seeds.flatMap(g => g.pairs).filter(p => {
    const f = p.first_difference
    return f?.seat === p.target && arms.every(arm => f[arm].type === 'discard')
  })
  const hit = (p, arm) => p[arm].source?.type === 'dian_pao' && p[arm].source.from === p.target
  const immediate = arm => pairs.filter(p => hit(p, arm) && p[arm].rev === p.first_difference.rev + 2).length
  const later = arm => pairs.filter(p => hit(p, arm)).length - immediate(arm)
  return [pairs.length, immediate('baseline'), immediate('candidate'), later('baseline'), later('candidate')]
}

// 仅汇总配置相同且牌墙互不重复的多批单副复验。保留每批的抽样数和机器人种子。
function repeatedDefense(batches) {
  const groups = new Map()
  for (const { c, seeds, versions } of batches) {
    const { wall_seeds, bot_seed, records, workers, timing, ...config } = c
    const key = JSON.stringify([versions, config])
    if (!groups.has(key)) groups.set(key, [])
    groups.get(key).push(seeds)
  }
  const results = []
  for (const series of groups.values()) {
    if (series.length < 2) continue
    const walls = series.flat().map(g => g.wall_seed)
    if (new Set(walls).size !== walls.length) continue
    const scores = series.map(seeds => seeds.map(({ pairs }) => {
      let net = 0, avoided = 0, saved = 0
      for (const p of pairs) {
        net += Math.round(6 * points(p.delta))
        for (const arm of arms) {
          const r = p[arm]
          if (r.source?.type !== 'dian_pao' || r.source.from !== p.target) continue
          const sign = arm === 'candidate' ? -1 : 1
          avoided += sign
          saved -= sign * Math.round(6 * points(r.hu_delta))
        }
      }
      return [net, avoided, saved]
    }))
    // 独立于对局随机流。每次同时抽取同一牌墙四个座位的三项差值。
    let state = 9195
    const draw = n => {
      state ^= state << 13
      state ^= state >>> 17
      state ^= state << 5
      return Math.floor((state >>> 0) * n / 4294967296)
    }
    const sums = [[], [], []]
    for (let i = 0; i < 2000; i++) {
      const total = [0, 0, 0]
      for (const batch of scores) {
        for (let j = 0; j < batch.length; j++) {
          const row = batch[draw(batch.length)]
          for (let k = 0; k < 3; k++) total[k] += row[k]
        }
      }
      total.forEach((x, k) => sums[k].push(x))
    }
    const pairs = walls.length * 4
    const metrics = sums.map((col, k) => {
      col.sort((a, b) => a - b)
      const sum = scores.flat().reduce((s, row) => s + row[k], 0)
      const show = n => signed(k === 1 ? 100 * n / pairs : n / (6 * pairs))
      return show(sum) + ' [' + show(col[49]) + ', ' + show(col[1949]) + ']'
    })
    results.push([series.map(rows => rows[0].wall_seed).join(' / '), pairs, ...metrics])
  }
  if (!results.length) return ''
  return '<h3>独立牌墙复验合计</h3><p>仅合并规则、版本、对手和预算相同，且牌墙种子互不重叠的单副实验。每批分别按牌墙整组抽样，合并 2,000 轮结果的 95% 区间。三列正值均表示 v9 改善。</p>' +
    table(['各批首种子', '配对', '每副多得（分）', '点炮率降幅（百分点）', '每副少赔（分）'], results)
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

function historyLabel(config) {
  return config.baseline_current_hand_only ? '（只看本副）'
    : config.baseline_without_personal_history ? '（仅保留水平估计历史）' : ''
}

// 只按第一次不同的动作分组。牌谱可能已分叉，无法据此归因于一次选择。
function wuhanDifferences(seeds, wind) {
  const name = a => a.type === 'dan_gang' ? (a.replace ? '单张杠补牌' : '单张杠不补')
    : ({ discard: '舍牌', pass: '过', chi: '吃', peng: '碰', an_gang: '暗杠', dian_gang: '点杠', jia_gang: '加杠', hu: '和' })[a.type] ?? a.type
  const groups = new Map()
  for (const { pairs } of seeds) {
    for (const { first_difference: f, delta, target } of pairs) {
      if (!f || f.seat !== target) continue
      const from = name(f.baseline), to = name(f.candidate)
      const key = from + '/' + to
      const row = groups.get(key) ?? { from, to, count: 0, sum: 0 }
      row.count++
      row.sum += points(delta)
      groups.set(key, row)
    }
  }
  if (!groups.size) return ''
  const rows = [...groups.values()].sort((a, b) => b.count - a.count)
  return '<details><summary>按首次分歧查看得分</summary>' +
    '<p>只列目标位出现分歧的配对。同类动作也可能选择了不同的牌。分差包含后续所有选择，无法单独归因于第一步。单张杠包括皮子和癞子。</p>' +
    table(['基线动作', '候选动作', '配对数', wind ? '每风分差' : '每副分差', '合计分差'],
      rows.map(r => [r.from, r.to, r.count, signed(r.sum / r.count), signed(r.sum)])) + '</details>'
}

function results(r) {
  const { summary: s, config, seeds } = r
  const { paired: p, quality: q } = s
  if (!seeds.length) return '<p>没有完整种子组，无法汇总。</p>'
  const interval = p.ci95 ? p.ci95.map(signed).join(' 至 ') : '未计算'
  const evidence = { positive_interval: '区间为正', negative_interval: '区间为负', insufficient: '证据不足' }
  const control = r.status === 'ok' && !config.known_levels && !historyLabel(config) && JSON.stringify(config.candidate) === JSON.stringify(config.baseline)
  const metrics = arms.map((arm, i) => {
    const a = s[arm], t = r.timing?.[arm]?.turn
    return [
      i ? '基线' : '候选', fmt(a.mean_net), fmt(a.dealer.mean_net), fmt(a.non_dealer.mean_net),
      rate(a.attack.hu), rate(a.defense.dian_pao), rate(a.progress.first_live_wait.reached),
      t ? fmt(t.median_us) + ' / ' + fmt(t.p95_us) : '—',
    ]
  })
  const wuhan = s.candidate.progress.first_enough && arms.some(k => config[k].level === 5 && config[k].version >= 3)
    ? '<h3>武汉策略 · 按副统计</h3>' + table(
      ['目标位', '开口', '开口且够番', '首次够番前出牌数', '大和', '硬和', '金顶和牌', '每次点炮赔付', '承包总赔付'],
      arms.map((arm, i) => {
        const { progress: g, attack: a, defense: d } = s[arm]
        return [i ? '基线' : '候选', rate(g.first_open.reached), rate(g.first_enough.reached), fmt(g.first_enough.mean_discards),
          rate(a.da_hu), rate(a.hard_hu), rate(a.jin_ding), fmt(d.dian_pao.mean_loss), fmt(points(d.cheng_bao.total_loss))]
      })) + '<p>够番按已开口且普通硬自摸小和对三家均满六番计算，仍需满足牌形等规则。出牌数只统计达到门槛的牌局。大和、硬和和金顶可重叠。点炮与承包赔付可能重叠。</p>'
    : ''
  const wind = config.match_mode === 'one_wind'
  const personal = arms.flatMap((arm, i) => {
    const v = s[arm].stability
    return v?.personal_reads ? [[i ? '基线' : '候选', v.personal_reads, v.personal_adjusted ?? 0,
      v.personal_guarded ?? 0, v.personal_history ?? 0]] : []
  })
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
    ${personal.length ? table(['目标位', '对手观察次数', '权重有调整', '疑似随机，维持原权重', '有跨副打法记录'], personal) +
      '<p>每次搜索分别统计三家。权重调整次数不能直接用作改选次数。</p>' : ''}
    ${wind ? placementBreakdown(r) : ''}
    ${table(['目标位', '净分 / 副', '庄家', '闲家', '和牌', '点炮', '有效听牌', '行牌中位 / P95 (μs)'], metrics)}
    <p>已核对 ${escape(q.verified_replays)} 份回放，共 ${escape(q.decisions)} 次决策。模拟 ${escape(q.simulations)} 条分支，回退 ${escape(q.fallbacks)} 次。非法动作 ${escape(q.illegal_actions)} 次，未完成 ${escape(q.unfinished)} 副，回放差异 ${escape(q.replay_mismatches)} 副。</p>
    ${wuhan}
    ${wuhan ? wuhanDifferences(seeds, wind) : ''}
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
    <h2>${escape(profile(config.candidate, config.known_levels))} <span>对比</span> ${escape(profile(config.baseline))}${historyLabel(config)}</h2>
    ${config.baseline_without_personal_history ? '<p>两侧均用 L5。基线目标位保留跨副水平估计和本副选牌习惯，仅移除过去各副的选牌习惯。</p>' : ''}
    ${config.baseline_current_hand_only ? '<p>两侧均使用相同的策略和预算。只有基线的目标座位不读取已经结束的各副的行为摘要，积分与庄位仍照常更新。</p>' : ''}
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
const personal = []
const playStyles = []
const defense = []
const retrained = []
const modelGroups = new Map()
const calibrated = new Map()
const short = (p, known = false) => (p.level === 4
  ? `L4 v${p.version}${known ? ' 已知等级' : p.version === 9 ? ' 攻防评估' : p.version === 8 ? ' 新规重训' : p.version === 7 ? ' 稳定模拟' : p.version === 6 ? ' 行为校准' : p.version === 5 ? ' 分家估计' : p.version === 4 ? ' 统一攻防' : ''} · ${p.version >= 7 ? '最多 ' : ''}${p.budget.samples} 组`
  : p.level === 5 ? `L5 v${p.version} ${modelName(p)} · 最多 ${p.budget.samples} 组` : 'L' + p.level) + styleLabel(p)
for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue
  const response = JSON.parse(line)
  sections.push(section(response))
  if (response.result?.status !== 'ok') continue
  const { config: c, summary: s, timing } = response.result
  if (c.candidate.style !== c.baseline.style && s.paired.ci95 &&
      JSON.stringify({ ...c.candidate, style: c.baseline.style }) === JSON.stringify(c.baseline)) {
    playStyles.push([
      response.id, c.match_mode === 'one_wind' ? '每风' : '每副', short(c.candidate), short(c.baseline), s.pairs,
      rate(s.candidate.attack.hu), rate(s.candidate.defense.dian_pao),
      signed(s.paired.mean_delta), s.paired.ci95.map(signed).join(' 至 '),
    ])
  }
  if (c.candidate.level === 5 && c.candidate.style === c.baseline.style && s.paired.ci95 &&
      (c.baseline.level === 5 || (c.baseline.level === 4 && c.baseline.version === 9)) &&
      JSON.stringify(c.candidate.perception) === JSON.stringify(c.baseline.perception) &&
      JSON.stringify(c.candidate.budget) === JSON.stringify(c.baseline.budget)) {
    personal.push({ c, s, first: c.candidate.version === 4 && !s.candidate.wind ? firstDiscard(response.result) : null })
  }
  if (c.candidate.version === 9 && [4, 8].includes(c.baseline.version) && s.paired.ci95 &&
      JSON.stringify({ ...c.candidate, version: c.baseline.version }) === JSON.stringify(c.baseline)) {
    defense.push({ c, s, versions: response.result.versions, seeds: response.result.seeds, first: s.candidate.wind ? null : firstDiscard(response.result) })
  }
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
    response.id, c.match_mode === 'one_wind' ? '每风' : '每副', short(c.candidate, c.known_levels), short(c.baseline) + historyLabel(c), c.opponents.map(p => short(p)).join(' / '),
    s.pairs, signed(s.candidate.wind?.mean_net ?? s.candidate.mean_net), signed(s.baseline.wind?.mean_net ?? s.baseline.mean_net), signed(s.paired.mean_delta), s.paired.ci95?.map(signed).join(' 至 ') ?? '—',
    turn ? fmt(turn.median_us / 1000) + ' / ' + fmt(turn.p95_us / 1000) : '—',
  ])
}
if (playStyles.length) {
  console.log('<article><h2>同级打法风格对照</h2><p>每组只改变目标位风格。和牌和点炮统计候选侧，分差按该组的单副或整风净分计算。沿用同一批牌墙的多组对照会重复使用基线。</p>')
  console.log(table(['实验', '单位', '候选风格', '基线', '配对', '和牌', '点炮', '平均分差', '95% 区间'], playStyles))
  console.log('</article>')
}
if (personal.length) {
  console.log('<article><h2>L5 个人打法与自我对战</h2><p>圆点表示净分差，横线表示按牌墙整组抽样的 95% 区间。相同策略的自身对照用于检查复现性。同一批牌墙的多项对照不能累加为独立样本。</p>')
  for (const wind of [false, true]) {
    for (const candidate of new Set(personal.map(({ c }) => JSON.stringify(c.candidate)))) {
      const rows = personal.filter(({ c }) => JSON.stringify(c.candidate) === candidate && (c.match_mode === 'one_wind') === wind)
      if (rows.length) {
        console.log('<p>' + escape(profile(rows[0].c.candidate)) + '</p>')
        console.log(comparisonChart(rows, wind ? '风' : '副'))
      }
    }
  }
  const routes = personal.filter(({ c, s, first }) => first && c.baseline.level === 5 && c.baseline.version === 3 &&
    s.paired.dian_pao_reduction && s.paired.dian_pao_saved)
  if (routes.length) {
    console.log('<h3>大和路线 v4 对比武汉策略 v3</h3><p>单副对照按 v3 → v4 排列。点炮率降幅和每副少赔取全组的 v3 减 v4，方括号内为 95% 区间。最后三列只统计第一次分歧为两张不同普通舍牌的配对，分别记录该张点炮和此后本人再出牌点炮。</p>')
    console.log(table(['首种子', '分歧 / 配对', '大和', '点炮', '点炮率降幅（百分点）', '每副少赔（分）', '不同舍牌', '本张点炮', '后续点炮'],
      routes.map(({ c, s, first: [n, before, after, later, next] }) => [
        c.wall_seeds[0], s.quality.diverging_pairs + ' / ' + s.pairs,
        s.baseline.attack.da_hu.count + ' → ' + s.candidate.attack.da_hu.count,
        s.baseline.defense.dian_pao.count + ' → ' + s.candidate.defense.dian_pao.count,
        effect(s.paired.dian_pao_reduction, 100), effect(s.paired.dian_pao_saved),
        n, before + ' → ' + after, later + ' → ' + next,
      ])))
  }
  console.log('</article>')
}
if (defense.length) {
  console.log('<article><h2>攻防评估 v9 的实战收益</h2><p>v9 在 v8 的基础上增加逐张点炮预测，并在攻势相近时复核安全打法。默认 v4 也参与对照。圆点是每副或每风配对净分差，横线是按牌墙整组抽样的 95% 区间。横线跨过零时，仍无法确定收益方向。</p>')
  for (const wind of [false, true]) {
    const rows = defense.filter(({ c }) => (c.match_mode === 'one_wind') === wind)
    if (rows.length) console.log(comparisonChart(rows, wind ? '风' : '副'))
  }
  const hands = defense.filter(({ s }) => s.paired.dian_pao_reduction && s.paired.dian_pao_saved)
  if (hands.length) {
    const rows = hands.map(({ c, s }) => {
      const a = s.candidate, b = s.baseline
      const stats = key => [b, a].map(x => rate(key(x))).join(' → ')
      return [
        c.opponents.map(p => 'L' + p.level).join(' / '), c.wall_seeds[0], 'v' + c.baseline.version + ' → v9',
        stats(x => x.attack.hu), stats(x => x.defense.dian_pao),
        effect(s.paired.dian_pao_reduction, 100), effect(s.paired.dian_pao_saved),
        (a.stability?.forecast_changes ?? 0) + ' / ' + (a.stability?.forecast_reviews ?? 0),
      ]
    })
    console.log('<h3>单副攻防变化</h3><p>和牌和点炮按对照 → v9 显示。点炮率降幅和每副少赔均为对照减 v9，正值表示改善。方括号内为 95% 区间。点炮支出只计本人放炮时实际承担的和牌结算，其他输赢计入净分。</p>')
    console.log(table(['对手', '首种子', '版本', '和牌', '点炮', '点炮率降幅（百分点）', '每副少赔（分）', '攻防改选 / 复核'], rows))
    console.log(repeatedDefense(hands))
    const changed = hands.filter(({ c, first }) => c.baseline.version === 8 && first[0])
    if (changed.length) {
      console.log('<h3>换牌后，风险去了哪里？</h3><p>只看 v8 和 v9 首次选了不同普通舍牌的对局。分开统计该张立即点炮和后来自己再次出牌点炮的次数。这些对局按动作分歧筛选，全桌点炮率请看上表。</p>')
      console.log(table(['对手', '首种子', '不同舍牌', 'v8 本张', 'v9 本张', 'v8 后续', 'v9 后续'],
        changed.map(({ c, first }) => [c.opponents.map(p => 'L' + p.level).join(' / '), c.wall_seeds[0], ...first])))
    }
  }
  console.log('<p>逐张风险仅用于有对手开口时的普通舍牌。下方各项可展开查看牌谱和复算请求。同批牌墙用于不同对照时，候选结果重复使用，不能合并计算样本量。</p></article>')
}
if (retrained.length) {
  console.log('<article><h2>新规重训后的实战净分</h2><p>v8 沿用 v7 的模拟预算与分批复核方法，重训了对手识别和打法分配。与 v7 的分差衡量重训效果。与默认 v4 的分差还包含模拟及决策方法的变化。</p>')
  for (const wind of [false, true]) {
    const rows = retrained.filter(({ c }) => (c.match_mode === 'one_wind') === wind)
      .sort((a, b) => b.c.baseline.version - a.c.baseline.version)
    if (rows.length) console.log(comparisonChart(rows, wind ? '风' : '副'))
  }
  console.log('<p>圆点表示配对平均分差。横线为按牌墙整组重采样的 95% 区间，覆盖零时仍无法确定收益方向。各行单独计算，重复使用的牌墙不计作新增样本。</p></article>')
}
if (reviews.length) {
  console.log('<article><h2>分批复核与模拟开销</h2><p>先用半数样本检查 L3 首选，需要比较其他动作、出现备选防守牌、样本过少或涉及连庄时用满预算。组数只统计目标位成功完成的搜索，续副另计。</p>')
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
