// node examples/arena-report.mjs < arena.jsonl > arena.html
// 生成不依赖网络或浏览器脚本的报告。展开分歧后可下载单独的 study 请求。
import { createInterface } from 'node:readline'

const escape = value => String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
const fmt = n => n == null ? '—' : n.toFixed(2)
const signed = n => n > 0 ? '+' + fmt(n) : fmt(n)
const points = q => q.num / q.den
const rate = stat => `${stat.count}（${(stat.rate * 100).toFixed(1)}%）`
const arms = ['candidate', 'baseline']

function profile(p) {
  const count = { none: '忽略弃牌', recent: '近期弃牌', approximate: '近似计牌', exact: '准确计牌' }
  const memory = p.perception ? count[p.perception.discard_count] : '完整感知'
  return `L${p.level} · ${memory}`
}

function download(name, label, requests) {
  const data = requests.map(q => JSON.stringify({ v: 1, ...q }) + '\n').join('')
  const href = 'data:application/x-ndjson;base64,' + Buffer.from(data).toString('base64')
  return `<a download="${name.replace(/[^a-zA-Z0-9-]/g, '-')}.jsonl" href="${href}">${label}</a>`
}

function example(report) {
  const { seeds, records, config, experiment_id } = report
  const saved = seeds.flatMap(g => g.pairs
    .filter(p => records[p.candidate.id] && records[p.baseline.id])
    .map(pair => ({ group: g, pair })))
  if (!saved.length) return ''
  const { group, pair: p } = saved.sort((a, b) => Math.abs(points(b.pair.delta)) - Math.abs(points(a.pair.delta)))[0]
  const diff = p.first_difference
  const links = arms.map((arm, i) => download(experiment_id + '-' + arm, ['候选牌谱', '基线牌谱'][i], [
    { id: 'load', method: 'replay.load', params: { game_id: 'sample', record: records[p[arm].id] } },
  ]))
  if (diff) {
    links.push(download(experiment_id + '-compare', '复算首次分歧', [
      { id: 'load', method: 'replay.load', params: {
        game_id: 'sample', record: records[p.candidate.id], until_rev: diff.rev,
      } },
      ...arms.map(arm => ({ id: arm, method: 'ai.decide', params: {
        game_id: 'sample', seat: p.target, expect_rev: diff.rev,
        profile: config[arm], bot_seed: config.bot_seed, explain: true,
      } })),
    ]))
  }
  const detail = diff ? `在 rev ${escape(diff.rev)} 时，候选选择 <code>${escape(JSON.stringify(diff.candidate))}</code>，基线选择 <code>${escape(JSON.stringify(diff.baseline))}</code>` : '两边的选择完全相同'
  return `<details><summary>最大绝对分差 · 种子 ${escape(group.wall_seed)} / ${escape(p.target)} 家 · ${signed(points(p.delta))} 分</summary>
    <p>${detail}。</p>
    <p>将任一下载文件单独输入 <code>wuhan-mahjong study</code>。整副分差还受后续行动影响。</p>
    <div class="links">${links.join('')}</div></details>`
}

function table(headers, rows) {
  const cells = (tag, data) => data.map(v => `<${tag}>${escape(v)}</${tag}>`).join('')
  return `<div class="scroll"><table><thead><tr>${cells('th', headers)}</tr></thead>
    <tbody>${rows.map(r => `<tr>${cells('td', r)}</tr>`).join('')}</tbody></table></div>`
}

function results(r) {
  const { summary: s, config, seeds } = r
  const { paired: p, quality: q } = s
  if (!seeds.length) return '<p>没有完整种子组，无法汇总。</p>'
  const interval = p.ci95 ? p.ci95.map(signed).join(' 至 ') : '未计算'
  const evidence = { positive_interval: '区间为正', negative_interval: '区间为负', insufficient: '证据不足' }
  const control = r.status === 'ok' && JSON.stringify(config.candidate) === JSON.stringify(config.baseline)
  const metrics = arms.map((arm, i) => {
    const a = s[arm], t = r.timing?.[arm]?.turn
    return [
      i ? '基线' : '候选', fmt(a.mean_net), fmt(a.dealer.mean_net), fmt(a.non_dealer.mean_net),
      rate(a.attack.hu), rate(a.defense.dian_pao), rate(a.progress.first_live_wait.reached),
      t ? fmt(t.median_us) + ' / ' + fmt(t.p95_us) : '—',
    ]
  })
  const rows = seeds.map(g => [g.wall_seed, g.dealer, signed(g.mean_delta), ...g.pairs.map(pair => signed(points(pair.delta)))])
  return `<div class="metrics"><div>配对净分差 / 副<strong>${signed(p.mean_delta)}</strong></div>
    <div>95% 区间 · ${control ? '自身对照一致' : escape(evidence[p.evidence])}<strong>${interval}</strong></div>
    <div>出现动作分歧的配对<strong>${escape(q.diverging_pairs)} / ${escape(s.pairs)}</strong></div></div>
    <p>对手依次为 ${escape(config.opponents.map(profile).join('、'))}。完成 ${escape(seeds.length)} 组，共 ${escape(s.games)} 副。</p>
    ${table(['目标位', '净分 / 副', '庄家', '闲家', '和牌', '点炮', '有效听牌', '行牌中位 / P95 (μs)'], metrics)}
    <p>已核对 ${escape(q.verified_replays)} 份回放，共 ${escape(q.decisions)} 次决策。非法动作 ${escape(q.illegal_actions)} 次，未完成 ${escape(q.unfinished)} 副，回放差异 ${escape(q.replay_mismatches)} 副。</p>
    ${example(r)}
    <details><summary>按种子和座位查看净分差</summary>${table(['种子', '庄家', '平均', 'A', 'B', 'C', 'D'], rows)}</details>`
}

function section({ id, error, result: r }) {
  if (error) return `<article><h2>${escape(id)} · 请求失败</h2><pre>${escape(JSON.stringify(error))}</pre></article>`
  const { experiment_id, config, failures } = r
  const rerun = download(experiment_id + '-run', '下载复跑请求', [{ id, method: 'arena.run', params: config }])
  const details = JSON.stringify({ versions: r.versions, config, summary: r.summary, timing: r.timing }, null, 2)
  return `<article><small>${escape(id)}　/　${escape(experiment_id)}</small>
    <h2>${escape(profile(config.candidate))} <span>对比</span> ${escape(profile(config.baseline))}</h2>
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
for await (const line of createInterface({ input: process.stdin })) {
  if (line.trim()) console.log(section(JSON.parse(line)))
}
console.log('</body></html>')
