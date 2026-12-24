// node training/report.mjs <实验目录> > report.html
// 脱机报告只嵌入可见信息和配对统计，按摘要指纹查找已评测的冻结模型。
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { createHash } from 'node:crypto'
import assert from 'node:assert/strict'

const root = process.argv[2]
const read = p => JSON.parse(readFileSync(join(root, p)))
const hash = p => createHash('sha256').update(readFileSync(join(root, p))).digest('hex')
const data = read('data/manifest.json')
const models = [['student', '模型 A · 有辅助'], ['raw', '无辅助对照']]
const files = readdirSync(root)
const speed = files.filter(n => /^benchmark-.*\.json$/.test(n)).map(read)
const esc = x => String(x).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
const fmt = n => n == null ? '—' : n.toFixed(2)
const signed = n => n > 0 ? '+' + fmt(n) : fmt(n)
const pct = n => n == null ? '—' : fmt(100 * n) + '%'
const num = n => n.toLocaleString('en-US')
const table = (head, rows) => `<div class="scroll"><table><thead><tr>${head.map(x=>'<th>'+x+'</th>').join('')}</tr></thead><tbody>${rows.map(r=>'<tr>'+r.map(x=>'<td>'+x+'</td>').join('')+'</tr>').join('')}</tbody></table></div>`
const tile = t => t[1] === 'z' ? ' 东南西北中发白'[+t[0]] : t[0] + ({w:'万',b:'筒',t:'条'})[t[1]]
const move = a => ({pass:'过',hu:'和',discard:'打',dan_gang:'杠'})[a.type] +
  (a.tile ? tile(a.tile) : '') + (a.replace ? '补牌' : '')
const training = [], epochs = [], arena = [], timing = []
let replays = 0
for (const [key, label] of models) {
  const dir = join(root, key)
  const sha = hash(key + '/model.pt')
  const log = read(key + '/training.json')
  assert.equal(log.meta.manifest, hash('data/manifest.json'))
  const best = log.epochs.find(x => x.epoch === log.best_epoch)
  const elapsed = log.epochs.reduce((s, x) => s + x.train_s, 0)
  training.push([label, num(log.meta.parameters), log.best_epoch, fmt(log.elapsed_s)+' 秒',
    num(Math.round(log.epochs.length * log.meta.train_rows / elapsed)), pct(best.accuracy), pct(best.top_tie_aware), fmt(best.value_rmse)])
  for (const e of log.epochs) epochs.push([label,e.epoch,fmt(e.train_s),e.train_ce.toFixed(4),e.ce.toFixed(4),
    pct(e.turn_accuracy),pct(e.claim_accuracy),pct(e.hu_recall)])
  for (const b of speed) {
    assert.equal(b[key].checkpoint, sha)
    const t = b[key].total
    timing.push([label,num(t.hands),fmt(t.seconds),fmt(t.hands_s),num(Math.round(t.decisions_s)),fmt(t.mean_batch),fmt(t.inference_s)])
  }
  for (const f of readdirSync(dir).filter(f=>/^arena-.*-\d+\.json$/.test(f)).sort()) {
    const report = read(key + '/' + f)
    const {config, summary:s} = report
    if (s.completed_seeds < 32) continue
    assert.equal(config.candidate.checkpoint, sha)
    assert.equal(report.status, 'ok')
    assert.equal(s.quality.verified_replays, s.completed_seeds*8)
    replays += s.quality.verified_replays
    const a = s.candidate, b = s.baseline
    const compare = f => pct(f(a))+' / '+pct(f(b))
    arena.push([label, config.opponents.map(p=>'L'+p.level).join(' · '),num(s.pairs),
      signed(s.paired.mean_delta),s.paired.ci95.map(signed).join(' ～ '),
      compare(x=>x.attack.hu.rate),compare(x=>x.defense.dian_pao.rate),compare(x=>x.progress.first_live_wait.reached.rate)])
  }
}

const labels = {keep_pi:'持癞留最后一皮',keep_lai:'保留多癞',pass_hu:'过一次小和',defense:'退一向听防守',small:'主动放小炮初筛'}
const branches = [], details = []
for (const [file, title] of [['branches.json','首批'], ['branches-confirm.json','复核'], ['stop-loss.json','止损']]) {
  if (!files.includes(file)) continue
  const report = read(file)
  for (const [key, label] of Object.entries(labels)) {
    const g = report.groups[key]
    if (!g?.positions) continue
    const {mean_delta:m,ci95:ci,baseline:b,candidate:a} = g
    const comparison = f => pct(f(b))+' → '+pct(f(a))
    const point = v=>Math.min(100,Math.max(0,50+v/2))
    const color = !ci || ci[0]*ci[1] <= 0 ? 'muted' : m>0 ? 'up':'down'
    const span = ci ? `<div class="plot ${color}"><i style="left:${point(ci[0])}%;width:${point(ci[1])-point(ci[0])}%"></i><b style="left:${point(m)}%"></b></div>` : '—'
    branches.push([label,title,g.positions+' × '+report.config.samples,`<strong class="${color}">${signed(m)}</strong>`,span,
      ci?.map(signed).join(' ～ ') || '—',comparison(x=>x.attack.hu.rate),comparison(x=>x.attack.by_source.gang_shang_hua.rate)])
    const cases = g.rows.toSorted((a,b)=>b.mean_delta-a.mean_delta).map(r=>{
      const p = r.position
      const diff = r.net_pairs.map(([b,a])=>a.num/a.den-b.num/b.den)
      assert(Math.abs(diff.reduce((a,b)=>a+b,0)/diff.length-r.mean_delta)<1e-6)
      return [r.wall+' · '+esc(r.seat)+' · '+r.rev,p.wall_left,tile(p.lai),p.hand.map(tile).join(' '),
        p.pending ? tile(p.pending.tile) : '—',move(r.baseline),move(r.candidate),signed(r.mean_delta),
        diff.filter(d=>d>0).length+' / '+diff.filter(d=>d<0).length]
    })
    details.push(`<details><summary>${label}　·　${title}　·　${g.positions} 个局面</summary>${table(
      ['墙 · 座 · 步','墙余','癞','本家手牌','待决牌','基准','尝试','平均分差','更优 / 更差'],cases)}</details>`)
  }
}
const t = read('student/training.json').meta
console.log(`<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>武汉麻将 · 单机训练实测</title>
<style>
:root{--ink:#183533;--line:#dbe4df;--leaf:#14765b;--grey:#5a6e71}
*{box-sizing:border-box}body{margin:0;background:#f6f7f3;color:var(--ink);font:15px/1.65 system-ui,"PingFang SC",sans-serif;font-variant-numeric:tabular-nums}
main,header>div{max-width:1280px;margin:auto;padding:28px clamp(16px,4vw,46px)} header{background:#123f39;color:white}
header small{color:#a9decd;font-weight:650;letter-spacing:2px}h1{font-size:clamp(26px,4vw,42px);margin:10px 0 5px}
h2{font-size:22px;letter-spacing:.3px;margin:26px 0 10px}header p{margin:0;color:#d4ece2}
section{margin-bottom:35px}p{color:var(--grey);max-width:98ch} .scroll{overflow:auto;border-radius:10px;background:white;border:1px solid var(--line);max-height:480px}
table{width:100%;border-collapse:collapse;font-size:14px;text-align:right;white-space:nowrap}th{background:#edf2ed;color:#4c625f;text-align:right;position:sticky;top:0;z-index:2}
td,th{padding:12px 13px;border-bottom:1px solid var(--line)}td:first-child,th:first-child{text-align:left;font-weight:600}tbody tr:hover{background:#f4f9f6}
summary{cursor:pointer;padding:10px 0;font-weight:600}details{border-bottom:1px solid var(--line)}
.up{color:var(--leaf)}.down{color:#ac4531}.muted{color:#586884}.plot{width:150px;position:relative;background:#e6ece9;height:2px;margin:auto}
.plot:before{content:"";position:absolute;height:22px;top:-10px;left:50%;background:#7e9188;width:1px}
.plot i,.plot b{background:currentColor;position:absolute;border-radius:4px;top:-1px;height:4px}
.plot b{top:-4px;height:10px;width:10px;margin-left:-5px;border-radius:100%}footer{color:var(--grey);font-size:13px}
</style><header><div><small>武汉麻将　/　口口番　　M1 — M3</small><h1>单机训练与同墙评测</h1>
<p>${num(data.config.hands)} 副 L2 示范　·　${num(data.decisions)} 个有效决策　·　${num(replays)} 副正式评测已回放</p></div></header>
<main><section><h2>01　冻结模型能否接近 L2？</h2>
<p>每组只替换一个座位，按四座轮换。净分差取模型减 L2，区间按整面墙重抽。三列比率均按模型 / L2 排列。区间跨零时，现有样本不足以确定优劣。</p>
${table(['模型','三家对手','配对数','每副净分差','95% 区间','和牌率','点炮率','活听率'],arena)}</section>
<section><h2>02　训练与推理开销</h2><p>采样含特征和回放，平均 ${fmt(data.hands_s)} 副/秒。训练用 ${num(t.train_rows)} 个有效决策，验证用另外 ${num(t.val_rows)} 个。L2 会在相近候选中抽取动作，最高概率命中率允许并列。训练总时长含准备、验证和保存，吞吐仅按参数更新阶段计。</p>
${table(['模型','参数量','选用轮次','训练总时长','决策/秒','实际动作一致率','最高概率命中率','净分 RMSE'],training)}
<details><summary>查看每轮交叉熵与分类结果</summary>${table(['模型','轮次','训练秒数','训练损失','验证损失','行牌一致率','响应一致率','和牌召回率'],epochs)}</details>
<p>以下为四家冻结模型在同一批新墙上的整副速度，包含全部规则运算、输入编码、CPU 推理和回放，不含 PPO 更新。模型 A 还需计算 L2 的候选牌效。</p>
${table(['模型','完成副数','总秒数','副/秒','有效决策/秒','平均批量','推理秒数'],timing)}</section>
<section><h2>03　改一次选择，净分会怎样？</h2><p>每行匹配同一批相容暗牌。按原始局面所在的墙重抽，圆点为尝试减基准的平均净分，横线为 95% 区间，竖线为零。比率按基准 → 尝试排列。这些局面来自四家 L2，后续由 L2 续打，留牌组另有持续保护条件。</p>
${table(['分支','批次','局面 × 样本','净分差','区间图','95% 区间','和牌率','杠上花率'],branches)}
<p>展开可按平均分差查看具体选择。单个局面的暗牌样本很少，极端结果仅适合复盘。小炮组只统计初筛提案。均匀重分配未知牌没有恢复其他人的私有过水与责任历史。</p>
${details.join('')}</section>
<footer>${esc(t.data.ruleset)}　·　牌谱 v${t.data.replay}　·　${esc(t.arch)}　·　PyTorch ${esc(t.torch)}　·　${esc(t.device.toUpperCase())}　·　随机种子 ${t.seed}</footer>
</main></html>`)
