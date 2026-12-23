// node examples/research-report.mjs examples/research-branches.jsonl < results.jsonl > research.html
// 页面内嵌结算枚举，离线切换。原始分支输入可选，仅用于显示手牌和下载复算请求。
import { readFileSync } from 'node:fs'

const read = path => readFileSync(path, 'utf8').split('\n').filter(l => l.trim()).map(l => JSON.parse(l))
const requests = new Map(process.argv.slice(2).flatMap(read).map(q => [q.id, q]))
const rows = read(0)
const esc = x => String(x).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;')
const fmt = x => x == null ? '—' : x.toFixed(2)
const signed = x => x > 0 ? '+' + fmt(x) : fmt(x)
const ci = x => x.ci95?.map(signed).join(' 至 ') ?? '证据不足'
const frac = q => q?.den === 1 ? q.num : q ? q.num + '/' + q.den : '—'
const table = (head, body) => '<div class="scroll"><table><thead><tr>' +
  head.map(h => '<th>' + esc(h) + '</th>').join('') + '</tr></thead><tbody>' +
  body.map(row => '<tr>' + row.map(v => '<td>' + esc(v) + '</td>').join('') + '</tr>').join('') +
  '</tbody></table></div>'
function download(q, label) {
  const data = Buffer.from(JSON.stringify(q) + '\n').toString('base64')
  return `<a download="${String(q.id).replace(/[^a-z0-9_-]/gi, '-')}.jsonl" href="data:application/x-ndjson;base64,${data}">${esc(label)}</a>`
}
const tile = t => t[1] === 'z' ? ' 东南西北中发白'[+t[0]] : t[0] + ({ w: '万', t: '条', b: '筒' })[t[1]]
function move(a) {
  const text = { pass: '过', hu: '和', discard: '打', chi: '吃', peng: '碰', an_gang: '暗杠', dian_gang: '点杠', jia_gang: '加杠', dan_gang: '单张杠' }
  return (text[a.type] ?? a.type) + (a.tile ? tile(a.tile) : '') + (a.use?.map(tile).join(' ') ?? '') +
    (a.type === 'dan_gang' ? a.replace ? '补牌' : '不补' : '')
}
const profile = p => 'L5 v' + p.version + ' ' + ({ aggressive: '进攻', defensive: '防守', big_hand: '做大牌', balanced: '均衡' })[p.style ?? 'balanced']
const tags = { weak_hand:'弱牌防守', small_raw:'放小初筛', small:'复核后放小', feed:'引导吃碰', pi: '投皮', last_lai: '最后一张癞子', add_kong: '加杠', first_open: '首次开口', fourth_open: '第四口', third_suit: '同色第三口', six_gap: '差一番起和', gold_gap: '差一番金顶', win_or_pass: '有和可选', small_win: '可和小和', rain: '下雨', push: '推金' }
const title = (id, text) => `<small>${esc(id)}</small><h2>${esc(text)}</h2>`

function payouts(id, r) {
  return title(id, '三笔计番与实际收付') + `<p>${r.winner} 和牌，按 ${r.payers.join('、')} 顺序逐家计番。末列为三家同时加一番带来的总收益变化，其他列保持原情景。</p>` +
    table(['情景', '三笔番数', '倍数', '和家收入', ...r.payers.map(s => s + ' 实付'), '共同加一番'],
      r.cases.map(x => [x.case.name, x.case.wind_hand ? '风一色' : x.case.fan.join(' / '), x.multipliers.join(' / '),
        x.passes_fan ? x.gain : '不足六番', ...r.payers.map(s => frac({ ...x.delta[s], num: -x.delta[s].num })), x.increment[3]])) +
    '<details><summary>查看规则与条件假设</summary><pre>' + esc(JSON.stringify({ rules: r.rules, cases: r.cases }, null, 2)) + '</pre></details>'
}

const policies = {standard:'原 L5', attack:'牌效优先', fold:'避炮优先', small_raw:'直接放小', small:'复核后放小', feed:'引导吃碰'}
const strategy = cfg => policies[cfg.defense.baseline] + ' → ' + policies[cfg.defense.candidate]
const defenses = rows.filter(x => x.result?.config?.defense)
const diagnostics = rows.filter(x => x.result && Object.hasOwn(x.result, 'plan'))
const seeds = new Set(defenses.flatMap(x => x.result.config.wall_seeds))

function comparison() {
  const panels = [0,1,2,3].map(k => {
    const body = defenses.map(({id, result:r}) => {
      const e = r.summary.effects[k]
      const d = e.interventions
      const c = d.candidate
      return [strategy(r.config) + (id === 'defense-confirm' ? '（复验）' : ''),r.walls.length,e.paired.pairs,signed(e.paired.mean_delta),ci(e.paired),c.attempts,c.target_cheap,c.heavy,
        d.avoided_large + ' / ' + d.added_large, d.gained_wins + ' / ' + d.lost_wins]
    })
    return '<div class="contrast"' + (k ? ' hidden' : '') + '>' + table(
      ['替换一家的打法','牌墙','配对','每副净分差','95% 区间','改打','目标小炮','当张大赔','避开 / 新增大赔','多和 / 少和'],body) + '</div>'
  })
  return '<article id="strategy"><small>01　/　防守对照</small><h2>主动放小炮，能少赔多少？</h2>' +
    '<p>每次只替换一个座位。净分差为新打法减去原打法。正值更好，95% 区间跨零时，收益方向仍不确定。</p>' +
    '<label>其余三家中采用新打法的家数 <select id="other-count">' + [0,1,2,3].map(k => '<option value="'+k+'">'+k+' 家</option>').join('') +
    '</select></label>' + panels.join('') +
    '<p>改打及当张结果统计候选策略。目标小炮只计当张由指定对手和牌、本人实付不超过 40 分的次数。大赔按和牌项实付至少 100 分统计。当张大赔只看改打的牌，避开与新增大赔比较整副结算。</p>' +
    '<small>共 '+seeds.size.toLocaleString('zh-CN')+' 个不同牌墙种子。各打法共享牌墙，16 种配桌按整面墙重抽。四个对手人数分组有重叠。</small>' +
    '<script>document.getElementById("other-count").addEventListener("change", e => document.querySelectorAll(".contrast").forEach((p,i) => p.hidden = i !== Number(e.target.value)))</script></article>'
}

// 固定另外三家为标准策略，每个目标座位每副只分到一类。按事后结果拆账，不能用来选牌。
function settlementGroups(r) {
  if (r.config.defense?.baseline !== 'standard' || !['small','small_raw'].includes(r.config.defense.candidate)) return ''
  const labels = ['目标家当张和，实付 ≤ 40','目标家当张和，实付 > 40','其他家当张和','没有一次改打直接结束']
  const buckets = labels.map(() => ({ count:0, delta:0, won:0, lost:0 }))
  const points = q => q.num / q.den
  for (const wall of r.walls) {
    const lineups = new Map(wall.tables.map(t => [t.lineup, t]))
    for (const [i, s] of Array.from('ABCD').entries()) {
      const original = lineups.get('AAAA').results[s]
      const table = lineups.get('A'.repeat(i) + 'B' + 'A'.repeat(3-i))
      const picks = table.attempts?.filter(x=>x.seat === s)
      if (!picks?.length) continue
      const result = table.results[s]
      const hit = picks.find(x=>x.response?.action.type === 'hu')
      const index = !hit ? 3 : hit.response.seat !== hit.pick.target ? 2 : points(result.hu_delta) < -40 ? 1 : 0
      const b = buckets[index]
      b.count++
      b.delta += points(result.net) - points(original.net)
      b.lost += Number(original.winner === s && result.winner !== s)
      b.won += Number(original.winner !== s && result.winner === s)
    }
  }
  return '<h3>改打之后，分数差在哪里？</h3>' +
    '<p>另三家固定为原 L5。按实际结果分组，每副只计一次。分组发生在终局后，不能用来预测改打是否有效。</p>' +
    table(['结果','涉及副数','合计净分差','多和 / 少和'],buckets.map((v,i)=>[labels[i],v.count,signed(v.delta),v.won+' / '+v.lost]))
}

function actions(r) {
  if (!r.config.defense) return ''
  return '<p>' + esc(profile(r.config.baseline)) + ' · 每张候选 ' + r.config.defense.probe_samples +
    ' 组响应采样 · 续打复核 ' + (r.quality.review_pairs ?? 0) + ' 对 · 复核截断 ' + (r.quality.truncated_reviews ?? 0) + ' 次</p>' +
    settlementGroups(r) + '<details><summary>查看改打次数和实际赔付</summary>' + table(
      ['对手用 B','实验侧','改打副数','改打次数','当张点炮','其中小炮','其中零赔','其中大赔','目标小炮','目标吃碰杠','当张合计实付'],
      r.summary.effects.flatMap(e => ['baseline','candidate'].map(side => {
        const t = e.interventions[side]
        return [e.other_candidates + ' 家',policies[r.config.defense[side]],t.hands,t.attempts,t.hits,t.cheap,t.free,t.heavy,t.target_cheap,t.target_claims,frac(t.paid)]
      }))) + '</details>'
}

function diagnosis(id, r) {
  const q = requests.get(id)
  const p = r.plan
  const heading = title(id, r.seat + ' 家 · ' + (p ? '防守选牌' : '保留原动作'))
  if (!p) return heading + '<p>没有满足研究条件的改打机会。</p>'
  const desc = a => a ? tile(a.tile) + (a.target ? ' → '+a.target+' 家' : '') : '保留原打法'
  return heading + (q ? '<p>手牌 ' + esc(q.params.position.hand.map(tile).join(' ')) + '　指示牌 ' + esc(tile(q.params.position.indicator)) + '</p>' : '') +
    '<p>最少 ' + p.shanten + ' 向听 · 每张 ' + p.samples + ' 组未知牌 · ' + p.review_pairs + ' 组独立续打复核</p>' +
    table(Object.values(policies),[Object.keys(policies).map(k => desc(p[k]))]) +
    (p.review ? '<p>预计点给目标家时平均实付 ' + fmt(p.review.hit_cost) + ' 分。复核中原打法均分 ' +
      signed(p.review.standard_net) + '，改打后 ' + signed(p.review.proposed_net) + '。</p>' : '') +
    (p.truncated ? '<p class="bad">复核截断，复核版保留原动作。</p>' : '') +
    '<details><summary>按舍牌和对手核对当张风险</summary>' +
    table(['舍牌','可改打','对手','当张和牌','平均番数','命中实付均值','零赔','小炮','大赔','吃碰杠'],
      p.detail.flatMap(d => Object.entries(d.by_seat).map(([s,x]) => [tile(d.tile),d.eligible?'是':'否',s,x.wins,
        fmt(x.mean_fan),fmt(x.mean_paid_on_hit),x.free,x.cheap,x.heavy,x.claims]))) +
    '</details>' + (q ? download(q,'下载防守诊断请求') : '')
}

function hits(r) {
  if (!r.results.some(x=>x.immediate)) return ''
  return '<details><summary>单看这一次舍牌的点炮结果</summary>' +
    table(['舍牌','实际和牌者','和牌次数','小炮','零赔','大赔','命中实付均值'],
      r.results.flatMap(x => Object.entries(x.immediate ?? {}).map(([s,v]) =>
        [move(x.action),s,v.hits,v.cheap,v.free,v.heavy,fmt(v.mean_paid_on_hit)]))) + '</details>'
}

function league(id, r) {
  const cfg = r.config
  return title(id, cfg.defense ? strategy(cfg) : profile(cfg.baseline) + ' → ' + profile(cfg.candidate)) +
    `<p>${r.walls.length} 个种子 · ${r.games} 副 · 已核对 ${r.verified_replays} 副回放 · 回退 ${r.quality.fallbacks} 次 · 每次搜索最多 ${cfg.baseline.budget.samples} 组</p>` +
    table(['另三家采用 B', '配对', '净分有变化', 'A 均分', 'B 均分', 'B − A', '95% 区间', '和牌 A → B', '点炮 A → B', '金顶 A → B', '大和 A → B'],
      r.summary.effects.map(({ baseline: a, candidate: b, changed_net: n, paired: p, other_candidates: k }) =>
        [k + ' 家', p.pairs, n, fmt(a.mean_net), fmt(b.mean_net), signed(p.mean_delta), ci(p),
          a.attack.hu.count + ' → ' + b.attack.hu.count, a.defense.dian_pao.count + ' → ' + b.defense.dian_pao.count,
          a.attack.jin_ding.count + ' → ' + b.attack.jin_ding.count, a.attack.da_hu.count + ' → ' + b.attack.da_hu.count])) +
    actions(r) + '<details><summary>五种配桌的表现</summary>' +
    table(['策略构成', '副数', 'A 和牌', 'B 和牌', 'A 实付 / 副', 'B 实付 / 副'],
      r.summary.compositions.map(({ baseline: a, candidate: b, candidates: n, games }) =>
        ['B'.repeat(n) + 'A'.repeat(4 - n), games, a?.attack.hu.count ?? '—', b?.attack.hu.count ?? '—', fmt(a?.defense.mean_paid), fmt(b?.defense.mean_paid)])) +
    '</details><details><summary>采集的关键局面 · 下载单步实验</summary><p>每项均为本人视角，含可用动作。用 study 模式执行下载文件。统计包含各配桌的重复局面，一次选择可有多个标签。</p>' +
    Object.entries(r.opportunities).map(([tag, n]) => `<div class="links"><b>${esc(tags[tag] ?? tag)} · ${n}</b>` +
      r.examples.filter(e => e.tag === tag).map(e => download(e.request,
        e.lineup + ' · ' + e.seat + ' 家第 ' + e.rev + ' 步 · ' + move(e.selected)) + (e.diagnose ? download(e.diagnose,'复算防守') : '')).join('') + '</div>').join('') + '</details>' +
    '<p>' + download({ v: 1, method: 'research.self_play', id, params: cfg }, '下载整组内战请求') + '</p>'
}

function efficiency(id, r) {
  const q = requests.get(id)
  const pos = q?.params.position
  const moves = r.candidates.filter(c => c.wuhan?.efficiency)
  const chosen = r.candidates.find(c => c.probability === 1)
  const kinds = { open: '两面', gap: '坎张', edge: '边张', pair: '对子', jiang: '将对' }
  return title(id, '第 ' + (r.rev + 1) + ' 步 · ' + move(chosen.action)) +
    (pos ? '<p>暗牌 ' + esc(pos.hand.map(tile).join(' ')) + '　指示牌 ' + esc(tile(pos.indicator)) + '</p>' : '') +
    '<p>v4 初选' + esc(move(r.search.v4_baseline)) + '，v5 初选' + esc(move(r.search.baseline)) +
    '。二阶进张按摸到有效牌后的最佳再进张数加权，未见张数包含其他玩家暗牌。</p>' +
    table(['舍牌', '向听', '未见进张', '采用的门子 · 自然进张', '二阶均值', '牌效加分', '进入模拟'],
      moves.map(c => {
        const plan = c.wuhan.efficiency
        const links = plan.blocks.flatMap(b => b.links.filter(l => l.used)
          .map(l => l.tiles.map(tile).join('') + kinds[l.kind] + ' ' + l.unseen + ' 张'))
        return [move(c.action), c.facts.shanten, c.facts.unseen_total, links.join('，') || '—',
          fmt(plan.second?.mean), signed(plan.adjustment), c.estimate ? '是' : '否']
      })) +
    moves.filter(c => c.wuhan.efficiency.second).map(c =>
      '<details><summary>' + esc(move(c.action)) + '后，摸到有效牌怎样打？</summary>' +
      table(['摸入', '未见张数', '可选舍牌', '下一层进张'], c.wuhan.efficiency.second.steps.map(s =>
        [tile(s.draw), s.copies, s.discard ? tile(s.discard) : '—', s.unseen])) + '</details>').join('') +
    (q ? download(q, '下载牌效复算请求') : '')
}

function branches(id, r) {
  const q = requests.get(id)
  const pos = q?.params.position
  const name = (id === 'rain-exit' ? '下雨与承包转移' : tags[String(id).split('-')[0]]) ?? ({ open: '首次开口复核', gold: '杠癞复核', win: '过和复核' })[String(id).split('-')[0]] ?? '局面复算'
  return title(id, name + ' · ' + r.seat + ' 家') +
    (pos ? '<p>手牌 ' + esc(pos.hand.map(tile).join(' ')) + '　指示牌 ' + esc(tile(pos.indicator)) +
      (pos.pending ? '　' + esc(pos.pending.from) + ' 家出 ' + esc(tile(pos.pending.tile)) : '') + '</p>' : '') +
    `<p>${r.sampling === 'peers' ? '按公开线索采样' : '均匀采样'} · 完整 ${r.complete_samples} 组 · 截断 ${r.truncated_samples} 组 · 回退 ${r.quality.fallbacks} 次 · 每次搜索最多 ${r.players[0].budget.samples} 组</p>` +
    table(['动作', '净分 / 副', '和牌', '金顶', '大和', '点炮', '零赔点炮', '和牌项实付 / 副'],
      r.results.map(({ action, stats: s }) => [move(action), fmt(s?.mean_net), s?.attack.hu.count ?? '—',
        s?.attack.jin_ding.count ?? '—', s?.attack.da_hu.count ?? '—', s?.defense.dian_pao.count ?? '—',
        s?.defense.free_deal_in.count ?? '—', fmt(s?.defense.mean_paid)])) +
    table(['左动作 − 右动作', '净分差', '95% 区间', '更好 / 持平 / 更差'],
      r.comparisons.map(x => [move(x.left) + ' − ' + move(x.right), signed(x.paired.mean_delta), ci(x.paired), [x.better, x.equal, x.worse].join(' / ')])) +
    hits(r) + (q ? download(q, '下载该局面复算请求') : '')
}
// 交互仅查表，所有基本分和倍率都由 Rust 结算器枚举。
function calculator(r) {
  const payload = JSON.stringify({ grid: r.grid.rows, factors: r.multipliers.rows }).replaceAll('<', '\\u003c')
  return `<article class="calculator"><small>01　/　条件结算</small><h2>多一番，值多少分？</h2>
  <p>假设 ${r.winner} 家已成牌，分别调整三笔结算番数与付款状态。10 包含更高番数。此处按普通番数判断金顶，暂不转移承包。</p>
  <div class="controls">${r.payers.map((s,i) => `<label>${s} 家　<output id="n${i}"></output> 番
    <input type="range" min="0" max="10" value="${i ? 10 : 9}" id="f${i}" aria-label="${s} 家番数">
    <select id="s${i}" aria-label="${s} 家开口状态"><option value="open">已开口</option><option value="closed">未开口未开杠</option><option value="kong_only">仅开杠</option></select></label>`).join('')}
    <div><label>上副金顶者 <select id="previous"><option value="">无</option><option>A</option><option>B</option><option>C</option><option>D</option></select></label>
    <label><input type="checkbox" id="bonus"> 将癞或风癞</label></div>
  </div><div class="figures" aria-live="polite"><div>当前总收益<b id="gain"></b></div><div>三家逐笔付款<b id="line"></b></div><div>只给 ${r.payers[0]} 家加一番<b id="single"></b></div><div>三笔都加一番<b id="all"></b></div></div>
  <small>番数来自引擎枚举，其他条件保持不变。三笔都满 6 番才起和，全部满 10 番才进金顶。调整开口状态时，请同时按实际牌局修正番数。</small>
  <script>
    const { grid, factors } = ${payload}
    const el = id => document.getElementById(id)
    function update() {
      const fan = [0,1,2].map(i => Number(el('f'+i).value))
      fan.forEach((v,i) => el('n'+i).textContent = v)
      const status = [0,1,2].map(i => el('s'+i).value)
      const price = values => {
        const row = grid[values.reduce((a,v) => a * 11 + Math.min(v,10), 0)]
        const match = factors.find(m => m.status.every((s,i) => s === status[i]) &&
          m.previous_jin_ding === (el('previous').value || null) && m.lai_bonus === el('bonus').checked &&
          m.jin_ding === (row.gain === 300))
        const line = row.base.map((b,i) => b * match.multipliers[i])
        return { line, total: line.reduce((a,b) => a+b, 0) }
      }
      const now = price(fan)
      el('gain').textContent = now.total + ' 分'
      el('line').textContent = now.line.join(' / ')
      el('single').textContent = '+' + (price(fan.map((n,i) => i ? n : n+1)).total-now.total)
      el('all').textContent = '+' + (price(fan.map(n => n+1)).total-now.total)
    }
    document.querySelector('.controls').addEventListener('input',update)
    update()
  </script></article>`
}

const payoff = rows.find(x => x.result?.grid?.rows?.[0]?.base && x.result.multipliers?.rows)?.result
const leagues = rows.filter(x => x.result?.walls)
const efficiencyRows = rows.filter(x => x.result?.candidates?.some(c => c.wuhan?.efficiency) && !x.result.search?.fallback)
const groups = rows.filter(x => x.result?.comparisons)
const games = leagues.reduce((n,x) => n + x.result.games, 0)
const samples = groups.reduce((n,x) => n + x.result.complete_samples, 0)
const sections = (items,render) => items.map(({id,result}) => '<article>' + render(id,result) + '</article>').join('')
console.log(`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>武汉麻将 · ${defenses.length ? "主动止损研究" : "牌理研究"}</title><style>
*{box-sizing:border-box}body{margin:0;background:#f3f3ec;color:#173331;font:15px/1.65 system-ui,sans-serif;font-variant-numeric:tabular-nums}
main{max-width:1120px;margin:auto;padding:35px 24px 90px}header{background:#103e3a;color:#fff;padding:36px;border-radius:18px}
header small{color:#b8e2d7;letter-spacing:2px}h1{font-size:clamp(26px,4vw,38px);margin:10px 0 20px;line-height:1.3}
nav{display:flex;gap:8px 26px;flex-wrap:wrap}nav a{color:#f0d598;text-decoration:none}h2{font-size:22px;margin:4px 0 12px}
article{padding:28px;background:white;border:1px solid #dde4dc;margin:18px 0;border-radius:15px}
section{margin:40px 0 12px}small,p{color:#466660}small{font-size:13px}p{margin:8px 0 16px}.links{display:flex;gap:12px 25px;flex-wrap:wrap;padding:6px 0}
a{color:#057963;text-underline-offset:4px}summary{padding:12px 0;cursor:pointer;font-weight:600}details{border-top:1px solid #dce6e0}
.scroll{overflow:auto;margin:12px 0}table{white-space:nowrap;border-collapse:collapse;font-size:14px;width:100%;text-align:right}
td,th{padding:9px 11px;border-bottom:1px solid #e4ece6}th{background:#f2f6f4;font-weight:500}tr:hover{background:#f5f8f4}
td:first-child,th:first-child{text-align:left}pre{overflow:auto;max-height:420px}input,select{font:inherit;accent-color:#137563}
.controls,.figures{display:grid;grid-template-columns:repeat(4,1fr);gap:14px}.figures{background:#ebf5ef;color:#155341;padding:18px;border-radius:10px;margin:20px 0 12px}
.controls label{display:block}select{width:100%;padding:6px;border-radius:6px;background:#fff;border:1px solid #c0d4ca;color:#1a4940}
input[type=range]{width:100%;display:block;margin:14px 0}.controls div label+label{margin-top:16px}output{font-weight:700}
.figures b{font-size:22px;display:block}.bad{color:#a13423}#other-count{width:auto;padding:5px 14px;margin-left:10px}.contrast td:nth-child(4){font-weight:bold;color:#08544c;background:#edf6ed}.contrast td:first-child{font-weight:600}article a{display:inline-block}
@media(max-width:730px){.controls,.figures{grid-template-columns:repeat(2,1fr)}article,header{padding:17px}main{padding:14px 12px}td,th{padding:8px}h2{font-size:19px}.figures b{font-size:18px}}
</style></head><body><main><header><small>武汉麻将　/　口口番　·　研究 08</small><h1>${defenses.length ? "主动止损与四家 L5 内战" : "规则收益与高级 AI 内战"}</h1>
<nav>${diagnostics.length ? '<a href="#diagnose">逐牌诊断</a>' : ''}${defenses.length ? '<a href="#strategy">止损策略对照</a>' : ''}${payoff ? '<a href="#pay">规则枚举</a>' : ''}<a href="#league">${games} 副内战</a><a href="#branch">${samples} 组局面配对</a></nav></header>
${rows.filter(x => x.error).map(x => '<p class="bad">' + esc(x.id + ' ' + x.error.message) + '</p>').join('')}
${efficiencyRows.length ? '<section><h2>01　/　门子质量与二阶进张</h2></section>' + sections(efficiencyRows, efficiency) : ''}
${defenses.length ? comparison() : ''}
<div id="pay">${payoff ? calculator(payoff) : ''}${sections(rows.filter(x => x.result?.grid),payouts)}</div>
<section id="league"><h2>02　/　替换一家策略的影响</h2><p>A 表示基线策略，B 表示候选。每面牌墙运行全部 16 种配桌，比较时只改变目标座位。分差为 B 减 A，区间按牌墙整组重抽。四行共享牌墙，同一策略四家均分为零。</p></section>
${sections(leagues,league)}
<section id="branch"><h2>03　/　同一局面，改走另一步</h2><p>每组复用同一批假设暗牌和后续牌墙，从决策时点算到本副结束。区间只描述给定局面与采样模型下的波动。重复使用的局面和样本不能视为独立实战。</p></section>
${sections(groups,branches)}
${diagnostics.length ? '<section id="diagnose"><h2>04　/　防守诊断</h2><p>当张响应和续打复核使用不同的未知牌样本。初筛只要有小炮机会就可能入选。</p></section>' + sections(diagnostics, diagnosis) : ''}</main></body></html>`)
