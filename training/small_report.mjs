import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';

const root = process.argv[2];
const read = f => JSON.parse(readFileSync(join(root,f),'utf8'));
const r = read('summary.json'), f = read('freeze.json'), m = read('m3-original.json').summary;
if (r.model !== f.model) throw Error('模型和评测不匹配');
const v = read('verification.json');
if (v.model !== f.model || v.verified !== r.groups.take.count) throw Error('直接回放与评测不匹配');
const g = r.groups, c = r.ci, n = x => x.toLocaleString('zh-CN');
const num = x => x.toFixed(2).replace('-', '−');
const signed = x => (x>0?'+':'')+num(x);
const pct = x => num(x*100)+'%';
const ci = t => t?'['+t.ci95.map(signed).join(', ')+']':'—';
const evidence = t => t.ci95[0]>0?'领先':t.ci95[1]<0?'落后':'差异未确定';
const table = (header,rows) => '<div class="scroll"><table><thead><tr>'+header.map(h=>'<th>'+h+'</th>').join('')+'</tr></thead><tbody>'+
    rows.map(row=>'<tr>'+row.map(x=>'<td>'+x+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>';
const compare = [['m7','M7 · 选择过和'],['a','模型 A'],['l2','标准 L2'],['ratio','按和额比例'],['always','遇机会必过']];
const breakdown = [['take','模型选择等'],['keep','模型选择和'],['eligible','全部机会'],['claim_take','其中接炮选择等'],['draw_take','其中自摸选择等']];
const bands = [['loss','≤ −100'],['low','−100 至 −50'],['near','−50 至 0'],['edge','0 至 25'],['high','> 25']];
const rows = list => list.map(([k,name])=>[name,n(g[k].count),...(g[k].count?
    [signed(g[k].estimate),signed(g[k].gain),ci(c[k]),pct(g[k].hu),pct(g[k].gold)]:Array(5).fill('—'))]);
const colors = (d) => d>0?'plus':'minus';
const pairs = [['m7_a','对模型 A'],['m7_l2','对 L2'],['m7_ratio','对比例规则'],['m7_always','对每次都过']];
const pane = pairs.map(([k,label])=>`<div class="pair"><div>${label}</div><b class="${colors(c[k].mean)}">${signed(c[k].mean)}</b><small>${ci(c[k])} · ${evidence(c[k])}</small></div>`).join('');
const headers = ['分组','机会','预计分差','实际分差','95% 区间','续打和牌率','续打金顶率'];
const matrices = r.cells.map((cells,i)=>`<div id="view${i}" ${i?'hidden':''}>`+table(
    ['和额 / 金顶','0–4 张','5–9 张','10–14 张','≥ 15 张'],
    ['< 20%','20% 至 < 30%','30% 至 < 40%','≥ 40%'].map((label,j)=>[label,...cells.slice(4*j,4*j+4).map(a=>{
        if(!a.n) return '—';
        const p = a.passed/a.n;
        return `<div class="cell" style="background:rgba(37,156,132,${0.04+p*.45})"><strong>${pct(p)}</strong><small>${a.passed} / ${a.n} 次</small><small>均过 ${signed(a.gain)} 分</small></div>`;
    })]))+'</div>').join('');
const html = `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>M7 · 小和以后，值得再等吗？</title>
<style>
*{box-sizing:border-box}body{margin:0;background:#f5f4ef;color:#162f2b;font:16px/1.65 -apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif;font-variant-numeric:tabular-nums}
main{max-width:1090px;margin:auto;padding:40px 22px 70px}header{padding:34px 36px;background:#103e37;color:#f6f8ef;border-radius:20px}
header small{color:#c7e2cd;font-weight:600;letter-spacing:1px}h1{font-size:clamp(28px,5vw,45px);letter-spacing:-1px;line-height:1.25;margin:16px 0}
header p{color:#dfede7;max-width:800px}h2{font-size:23px;line-height:1.4;margin:2px 0 14px}h3{font-size:17px;margin:24px 0 8px}
p{margin:10px 0}section{margin-top:20px;padding:25px 28px;background:white;border:1px solid #e2e6de;border-radius:16px;break-inside:avoid}
small,.note{color:#5c726a;font-size:13px;display:block}.note{margin-top:13px;font-size:14px}.pair b{font-size:28px;display:block}
.pairs{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:12px;margin:18px 0}.pair{background:#f3f6f3;border-radius:10px;padding:16px}
.plus{color:#007761}.minus{color:#ae4b31}.scroll{overflow-x:auto;margin:12px 0}table{width:100%;border-collapse:collapse;font-size:14px;white-space:nowrap}
td,th{text-align:right;padding:10px 9px;border-bottom:1px solid #e4e8e3}td:first-child,th:first-child{text-align:left;font-weight:600}
th{color:#536c62;background:#f2f5f3}button{cursor:pointer;font:inherit;background:white;padding:5px 16px;border:1px solid #89aba0;border-radius:22px;color:#14564c;margin:4px 3px}
button[aria-pressed=true]{background:#14564c;color:white}.cell{padding:9px 12px;border-radius:7px;min-width:130px}.cell strong{font-size:19px}.cell small{color:#344e47}
footer{margin:20px 0;color:#5c726a;font-size:13px;overflow-wrap:anywhere}@media(max-width:600px){main{padding:14px 10px}section,header{padding:18px 14px}.pairs{grid-template-columns:1fr 1fr}.pair{padding:10px}.pair small{font-size:12px}}
</style><main>
<header><small>武汉麻将　/　M7　·　APPLE M4 PRO</small>
<h1>小和以后，值得再等吗？</h1>
<p>冻结模型 A，对三家 L2。每副仅在第一次符合条件的小和机会比较两条路径，等待后恢复 A。以整副净分判断收益。</p>
<small>${n(r.walls)} 面新墙　 /　 ${n(r.hands)} 个座次　 /　 ${n(g.eligible.count)} 次机会　 /　 ${n(g.take.count)} 次选择等</small></header>
<section><h2>整副收益</h2><p>M7 相对各基线的每副净分差，含未触发的座次。括号内为按整面墙配对重抽的 95% 区间。</p>
<div class="pairs">${pane}</div>
${table(['策略','净分 / 副','和牌率','金顶率'],compare.map(([k,name])=>[name,signed(r.metrics[k].net),pct(r.metrics[k].hu),pct(r.metrics[k].gold)]))}
<p class="note">同墙轮换四座，四家 L2 的平均净分因结算守恒为零。比例规则在当前可见和额不超过参考金顶额的 ${pct(f.ratio_cut)} 时过一次，阈值由训练集确定。M7 相对 A 的和牌率变化为 ${signed(c.hu_pp.mean)} 个百分点，金顶率变化为 ${signed(c.gold_pp.mean)} 个百分点。</p></section>
<section><h2>模型在什么情况下选择等</h2>
<p>模型放弃了 ${pct(g.take.count/g.eligible.count)} 的合格小和。下表是两组机会在决策时的平均值。</p>
${table(['选择','当前可见和额','和额 / 金顶','未见自摸和张','牌墙余张','三家公开固定番合计'],
    ['take','keep'].map(k=>[k==='take'?'再等':'立即和',num(g[k].now),pct(g[k].ratio),num(g[k].self_live),num(g[k].wall),num(g[k].sum_fan)]))}
<p>颜色越深，选择等待的比例越高。行按当前和额占参考金顶额的比例分组，列为继续打后未见的自摸和张数。</p>
<nav>${['全部机会','接炮机会','自摸机会'].map((l,i)=>`<button aria-pressed="${!i}" aria-controls="view${i}">${l}</button>`).join('')}</nav>
${matrices}<p class="note">每格显示过和率、过和次数与机会数，以及如果本格所有机会都过一次的平均分差。未见张可能在其他人手中。分组仅用于描述行为，样本少的格子波动较大。</p></section>
<section><h2>等与和的分界</h2>
<p>分差统一取过一次减立即和。对模型选择立即和的局面，也列出如果过和会怎样。和牌率和金顶率均按过和分支的机会总数计算。</p>
${table(headers,rows(breakdown))}
<h3>按模型预测的净分差分组</h3>${table(headers,rows(bands))}
<p class="note">组别边界按右端包含，预测超过零才等。每个原局面只观测一组配对结果。正负分差不代表单副必然输赢。</p></section>
<section><h2>改变选择后，分数从哪里来</h2>
<p>将 ${n(v.verified)} 个座次逐一从发牌开始重跑，实际出牌与保存分支的结果全部一致。相对立即和，${g.take.positive} 次多得分，${g.take.zero} 次持平，${g.take.negative} 次少得分。</p>
${table(['过和后的结果','次数','累计分差'],[
  ...[['gold','本座金顶'],['other_hu','本座其他和牌'],['no_hu','本座没有和牌']].map(([k,label])=>[label,n(v.groups[k].count),signed(v.groups[k].net)]),
  ['合计',n(v.verified),signed(c.m7_a.mean*r.hands)]])}
<p class="note">这是按终局结果分账。决策前并不知道哪副能和牌，也无法保证下一批牌会出现相同比例的金顶。</p></section>
<section><h2>复核 M3 的 ${n(m.cases)} 个局面</h2>
${table(['续打条件','过和净分差 / 次','95% 区间','和牌率','金顶率'],[
['均匀分配未知牌',signed(m.uniform.mean),ci(m.uniform),pct(m.original_hu),pct(m.original_gold)],
['还原原始对局',signed(m.real.mean),ci(m.real),pct(m.hu.mean),pct(m.gold.mean)]])}
<p class="note">同一公开局面和相同首步。原始对局保留了真实对手手牌、牌墙、过水和责任历史，也使用原始版本号与随机流。两列环境差异不能全部归因于某个单独因素。该复核未参与 M7 训练。</p></section>
<section><h2>训练与核验</h2>
${table(['阶段','牌墙','过和机会','耗时（秒）'],[['训练集',f.train],['开发集',f.dev],['独立保留集',r.test]].map(([k,v])=>[k,n(v.walls),n(v.cases),num(v.seconds)]))}
<p>模型为 ${f.kind}。拟合与选型用时 ${num(f.seconds)} 秒，按开发集收益差预测误差选型。保留集预测误差为 ${num(r.error.rmse)} 分（RMSE）。</p>
<p class="note">训练和评测采集时间存在重叠。测试集每面墙另跑一副四家 L2。所有真实分支均经引擎回放。另将 A 与 M7 各 ${r.live.hands_each} 个座次实际逐步选牌，和配对结果逐座一致。区间基于 ${n(r.reps)} 次整墙重抽，未涵盖重新训练的变动。仅适用当前单副规则及指定对手。</p></section>
<footer>模型 SHA-256　${f.model}<br>冻结基线 SHA-256　${f.parent}</footer>
</main><script>const buttons=Array.from(document.querySelectorAll('button'));buttons.forEach((b,i)=>b.addEventListener('click',()=>buttons.forEach((item,j)=>{item.setAttribute('aria-pressed',i===j);document.getElementById('view'+j).hidden=i!==j})))</script></html>`;
writeFileSync(join(root,'report.html'),html);
