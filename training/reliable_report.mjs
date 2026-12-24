// 只读封存汇总，输出无外部依赖的本地报告。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {num,styles} from './ppo_charts.mjs';
const root=process.argv[2], file=k=>join(root,k),read=k=>JSON.parse(readFileSync(file(k+'.json'),'utf8'));
const hash=k=>createHash('sha256').update(readFileSync(file(k))).digest('hex');
const plan=read('design'),lock=read('freeze'),arena=read('evaluation'),check=read('verification'),sample=read('sampling-check');
const sets=[['test','三家 L2'],['weak','三家 L1'],['mixed','L1、L2、L3']];
const arms=[['pure','M13-A 纯 L2'],['pool','M13-B 混合池']];
const labels={a:'模型 A',m7:'M7',m11:'M11',m12:'M12',pure:'M13-A 纯 L2',pool:'M13-B 混合池',l2:'L2'};
const tables=sets.map(([k])=>read(k+'-summary')),probes=arms.map(([k])=>read(k+'-probe')),strata=read('strata');
if([lock,arena,strata,...tables,...probes].some(x=>x.design!==hash('design.json'))||
   [arena,strata,...tables,...probes].some(x=>x.freeze!==hash('freeze.json'))||
   check.eval!==hash('evaluation.json')||check.sampling!==hash('sampling-check.json')||
   tables.some((t,i)=>t.source!==hash(sets[i][0]+'/done.json')||check.checks[sets[i][0]].source!==t.source||
      strata.distribution[sets[i][0]].source!==t.source||
      t.summary.n!==plan.splits[sets[i][0]][1]||t.summary.seats!==4*t.summary.n)||
   arms.some(([k],i)=>lock[k].model!==hash(k+'/model.pt')||probes[i].source!==hash(k+'/probe/done.json')||
      ['train','cal'].some(s=>lock[k].sources_sha[s]!==hash(k+'/'+s+'/done.json'))||
      sample[k].hash!==lock[k].sources_sha.train||strata[k].source!==probes[i].source))
    throw Error('权重、数据来源或验证记录不匹配');
const sign=(x,n=3)=>(x>0?'+':'')+x.toFixed(n).replace('-','−');
const pct=x=>(x*100).toFixed(2)+'%';
const band=(v,n)=>'['+v.ci95.map(x=>sign(x,n)).join(', ')+']';
const cell=(v,n=3)=>v?sign(v.mean,n)+'　'+band(v,n):'—';
const flat=x=>x==null?'—':sign(x,2);
const tab=(head,rows)=>'<div class="scroll"><table><thead><tr>'+head.map(k=>'<th>'+k+'</th>').join('')+
    '</tr></thead><tbody>'+rows.map(([name,...values])=>'<tr><th>'+name+'</th>'+values.map(v=>'<td>'+v+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>';
function plot(rows){
 const limit=Math.max(.001,...rows.flatMap(([name,v])=>v.ci95.map(Math.abs)))*1.04;
 const x=t=>50+50*t/limit;
 return '<div class="row axis"><div>配对比较</div><div>−'+limit.toFixed(2)+'<span>0</span>+'+limit.toFixed(2)+'</div><span>分 / 副</span><span>双侧 95% 区间</span></div>'+
 rows.map(([name,v])=>{
   const [l,h]=v.ci95;
   return `<div class="row ${l>0?'up':h<0?'down':''}"><div>${name}</div>
   <div class="plot"><div class="bar" style="left:${x(l)}%;width:${x(h)-x(l)}%"></div><i style="left:${x(v.mean)}%"></i></div>
   <strong>${sign(v.mean)}</strong><span>${band(v,3)}</span></div>`;
 }).join('');
}
const bins={nonpos:'≤ 0',tiny:'(0, 10]',low:'(10, 20]',mid:'(20, 40]',high:'> 40'};
const families={discard:'只有舍牌',response:'不可和的响应',other:'含杠等其他选择',hu:'可和时继续打',small:'其中合格小和',chi_pass:'吃改过',peng_pass:'碰改过',skip_draw:'单张杠补改为不补'};
const choices=['m12','pure','pool'];
function board([k,title],i){
 const s=tables[i].summary,c=s.ci,st=read(k+'/done'),dist=strata.distribution[k];
 return `<div id="table-${k}" ${i?'hidden':''}>
 <p class="hint">${title}　·　${num(s.n)} 面新墙　·　${num(s.seats)} 参评座次　·　${(st.seconds/60).toFixed(2)} 分钟　·　${((st.n-st.resumed)/st.seconds).toFixed(2)} 面墙/秒</p>
 ${tab(['策略','净分/副','和牌率','金顶率','点炮率','大和率','杠上花率'],Object.entries(labels).map(([name,label])=>{
 const v=s.totals[name];return [label,sign(v.net),...[v.hu,v.gold,v.dealt_in,v.big,v.flower].map(pct)]}))}
 ${plot([['混合池 − 纯 L2',c.pool_vs_pure],...arms.flatMap(([a,label])=>['m12','m11','m7','a','l2'].map(b=>[label+' − '+labels[b],c[a+'_vs_'+b]]))])}
 <h3>改打时预计能多得几分</h3>
 ${tab(['模型','改打座次','覆盖率','预计/次','实际/次','高估量/次及 95% 区间'],choices.map(a=>{
 const v=s.details[a];return [labels[a],num(v.n),pct(v.rate),flat(v.pred),flat(v.actual),cell(c[a+'_all_bias'],2)]}))}
 <p class="hint">高估量为预计减实际。三种策略实际选择的起点不同，统一样本上的误差见下方独立诊断。</p>
 <details><summary>按预测分档核对兑现情况</summary>
 ${tab(['策略','预测档位','数量','平均预计','实际分差/次及 95% 区间'],choices.flatMap(a=>Object.entries(bins).map(([b,l])=>{
 const v=s.details[a].bins?.[b]??{n:0};return [labels[a],l,num(v.n),flat(v.pred),cell(c[a+'_bin_'+b],2)]})))}</details>
 <details><summary>新策略是否在 M12 给低分的地方改打</summary>
 ${tab(['模型','此刻 M12 预估','次数','预计/次','实际/次','贡献/副及 95% 区间'],arms.flatMap(([a,l])=>['below','above'].map(g=>{
 const v=s.details[a]['prior_'+g];return [l,g==='below'?'≤ 10':'> 10',num(v.n),flat(v.pred),flat(v.actual),cell(c[a+'_prior_'+g+'_gain'])]})))}
 <p class="hint">用此刻同一对候选的旧估值分组，预计列为新模型的预测。M12 可能在更早的决策处已经改打。</p></details>
 <h3>每种动作对整场净分的贡献</h3>
 ${tab(['首次改动相对 A',...choices.map(a=>labels[a])],Object.entries(families).map(([g,l])=>[l,...choices.map(a=>num(s.details[a][g].n)+' 次　'+sign(c[a+'_'+g+'_gain'].mean))]))}
 <p class="hint">前四行互斥，合计为相对 A 的每副增量。后四行是交叉细分，单张杠补改为不补也可能换了牌。</p>
 <p>混合池减纯 L2 的每副净分差中，合格小和贡献 ${cell(dist.ci.pool_vs_pure_small)}，其余改打贡献 ${cell(dist.ci.pool_vs_pure_rest)}。按各自真正改打的动作归类，不能推断只开放过小和的效果。</p>
 <details><summary>放弃单张杠补后改为普通舍牌的预测偏差</summary>
 ${tab(['策略','次数','占改打比例','预计/次','实际/次及 95% 区间','贡献/副及 95% 区间'],choices.map(a=>{
 const r=dist.counts[a],v=r.to_discard;
 return [labels[a],num(v.n),pct(v.n/r.picked),flat(v.pred),cell(dist.ci[a+'_to_discard'],2),cell(dist.ci[a+'_to_discard_gain'])]}))}
 <p class="hint">这一组和上表的打出特殊牌不补分开统计。训练集中，纯 L2 有 ${num(strata.distribution.pure.to_discard)} 个此类候选，混合池有 ${num(strata.distribution.pool.to_discard)} 个。候选占比和实战采纳占比对应不同的选择过程。</p></details>
 <h3>校准和保守改打是否有效</h3>
 ${tab(['训练组','原始估值 > 0','校准后 > 0','校准后 > 波动量','最终减原始及 95% 区间'],arms.map(([a,l])=>
 [l,...[a+'_raw',a+'_cal',a].map(t=>sign(s.totals[t].net)),cell(c[a+'_vs_raw'])]))}
 <p class="hint">三列都是独立执行首改的整场均分。波动量合并网络之间的差异与校准参数的波动，仅作改打保护。正式版本使用第三列。</p>
 </div>`
}
function diag([arm,title],i){
 const s=probes[i].summary, byTable=strata[arm].tables;
 const names={m12:'M12',pure_raw:'纯 L2 · 原始',pure:'纯 L2 · 校准后',pool_raw:'混合池 · 原始',pool:'混合池 · 校准后'};
 return `<div id="probe-${arm}" ${i?'hidden':''}>
 <p class="hint">${title}采集　·　${num(s.roots)} 个起点，来自 ${num(s.walls)} 面不同的墙。三种模型在同一批动作对上作答，每个起点的收益取 4 对续打均值。</p>
 ${tab(['M12 首改处','起点','预计','实际','高估量及 95% 区间','分档误差','均方根误差'],Object.entries(names).map(([k,l])=>{
 const v=s.groups.first[k];return [l,num(v.n),flat(v.pred),flat(v.actual),cell(s.ci['first_'+k],2),v.ece.toFixed(2),v.rmse.toFixed(2)]}))}
 <p class="hint">分档误差按各预测档位内的平均预估与实际之差取绝对值，再按样本数加权。均方根误差包含留在动作标签中的随机波动。</p>
 <details><summary>在全部起点、随机探索等不同集合上复核</summary>
 ${tab(['集合','模型','起点','高估量','分档误差','均方根误差'],Object.entries({all:'全部起点',random:'随机探索',hu:'其余可和',nonhu:'全部非和牌',...(s.groups.weak_first?{weak_first:'其中弱桌首改'}:{})}).flatMap(([g,label])=>choices.map(k=>{
 const v=s.groups[g][k];return [label,labels[k],num(v.n),flat(v.bias),v.ece.toFixed(2),v.rmse.toFixed(2)]})))}</details>
 <h3>同一批小和机会，放弃和牌能多得几分</h3>
 ${tab(['对手','合格小和','实际均值及 95% 区间','M12 预计','纯 L2 预计','混合池预计'],Object.entries(byTable).map(([k,v])=>{
 const r=v.small;return [{l2:'三家 L2',weak:'三家 L1',mixed:'L1、L2、L3',a:'三家 A'}[k],
 num(r.n),cell(r.ci.actual,2),...choices.map(t=>flat(r.models[t].pred))]}))}
 <p class="hint">按对手拆分是看到总体误差后补做的探索性诊断。表中把所有入选的合格小和都改为继续打，另一路立即和。这里不要求模型真的会放弃小和，不能直接推算整副净分。</p>
 </div>`;
}

const weak=tables[1].summary,primary=weak.ci.pool_vs_pure;
const select=(id,items)=>'<select aria-label="'+(id==='table'?'评测桌型':'诊断来源')+'" id="'+id+'">'+items.map(([key,label])=>'<option value="'+key+'">'+label+'</option>').join('')+'</select>';
const elapsed=st=>((st.n-st.resumed)/st.seconds).toFixed(2);
const html=`<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>M13 · 动作价值和弱桌退化</title>${styles}
<style>
.row{grid-template-columns:200px 1fr 78px 154px}
header strong{color:#ffe7ac}a{color:var(--green)}.axis{margin-top:14px}
h3{margin:25px 0 8px;font-size:16px}details summary{padding:6px 0}
.axis div:nth-child(2){position:relative}.axis div:nth-child(2) span{position:absolute;left:50%;transform:translateX(-50%)}
tbody tr:first-child th{background:none}th,td{padding:9px 10px}
@media(max-width:720px){.row{grid-template-columns:1fr auto}.row strong{grid-row:1;grid-column:2}.row .plot{grid-row:2;grid-column:1/-1}.row>span{grid-row:3;grid-column:1/-1}.axis{display:none}}
</style></head><body><main>
<header><small>武汉麻将 · M13　/　Mac mini M4 Pro</small>
<h1>混合对手能改善弱桌表现吗？</h1>
<p>三家 L1 桌上，混合池减纯 L2 为 <strong>${sign(primary.mean)} 分/副</strong>，配对 95% 区间 ${band(primary,3)}。${primary.ci95[0]>0?'本轮混合池领先。':primary.ci95[1]<0?'本轮纯 L2 领先。':'现有样本未能区分两种训练方式。'}</p>
<div class="grid">${[['弱桌 · M12 − M11','m12_vs_m11'],['弱桌 · 纯 L2 − M11','pure_vs_m11'],['弱桌 · 混合池 − M11','pool_vs_m11'],['弱桌 · 混合池 − M12','pool_vs_m12']].map(([l,k])=>'<div><small>'+l+'</small><b>'+sign(weak.ci[k].mean)+'</b></div>').join('')}</div></header>
<section><h2>比较训练方式与上一轮</h2>
<p>每个格子给出前者减后者的平均净分差和配对 95% 区间。正值表示前者得分高。每列内共用牌墙、庄位、对手与机器人种子。</p>
${tab(['分/副',...sets.map(v=>v[1])],Object.entries({pool_vs_pure:'混合池 − 纯 L2',m12_vs_m11:'M12 − M11',pure_vs_m12:'纯 L2 − M12',pool_vs_m12:'混合池 − M12',pure_vs_m11:'纯 L2 − M11',pool_vs_m11:'混合池 − M11'}).map(([k,l])=>[l,...tables.map(t=>cell(t.summary.ci[k],2))]))}
<p class="hint">M13-A 和 M13-B 采同一批发牌与学习座位。A 组全用三家 L2，B 组 50% 三家 L2、25% 三家 L1、12.5% 各一家 L1/L2/L3、12.5% 三家模型 A。校准也跟随各自的对手分布。</p></section>
<section><div class="head"><h2>七种策略的完整对局</h2>${select('table',sets)}</div>
${sets.map(board).join('')}</section>
<section><div class="head"><h2>在相同局面复核估值</h2>${select('probe',arms)}</div>
${arms.map(diag).join('')}</section>
<section><h2>采样与拟合速度</h2>
${tab(['组别','阶段','发牌墙数','起点','配对续打','秒','墙/秒','对/秒'],arms.flatMap(([a,l])=>Object.entries({train:'训练',cal:'校准',probe:'独立诊断'}).map(([k,s])=>{
 const v=read(a+'/'+k+'/done');return [l,s,num(v.n),num(v.roots),num(v.pairs),v.seconds.toFixed(1),elapsed(v),(v.pairs/v.n*Number(elapsed(v))).toFixed(1)]})))}
${tab(['训练组','M12 首改','其余可和','随机普通决策','网络拟合秒','校准拟合秒','模型'],arms.map(([a,l])=>{
 const v=lock[a];return [l,...v.sources.map(num),v.seconds.toFixed(2),v.cal_seconds.toFixed(2),'<a href="'+a+'/model.pt">model.pt</a>']}))}
<p class="hint">每次采集用 3 个进程，每个用 4 个引擎线程。耗时取实际经过时间。每组有 8 个网络，每个训练 8 轮，同一面墙上的起点共同重加权。训练耗时主要用于得到终局标签。</p>
<details><summary>混合池实际入选了哪些桌型</summary>
${tab(['对手','发牌数','发牌占比','训练起点数','起点占比'],['三家 L2','三家 L1','L1、L2、L3','三家模型 A'].map((l,i)=>{
 const n=sample.pool.wall_tables[i],s=sample.pool.selected_tables[i];
 return [l,num(n),pct(n/plan.splits.train[1]),num(s),pct(s/sample.pool.roots)]}))}
<p class="hint">各桌型首改及可和机会有多有少，因此起点占比和发牌占比会有差异。一个起点给一份训练标签。</p></details></section>
<section><h2>读数范围和核验</h2>
<p>每次只考虑模型 A 的选择和一个合法备选。M12 的首改由旧模型预估增益超过 10 触发。M13 在全部可比较时刻独立判断，一副最多改一次，此后继续用 A。未按实战结果回选模型。</p>
<p>实战有 ${num(tables.reduce((n,t)=>n+t.summary.n,0))} 面新墙，轮换四个被测座位。以整墙为单位重抽 ${num(plan.draws)} 次。正式主比较为弱桌混合池减纯 L2。其他对比供诊断，未校正多重比较，区间也未计入重新训练带来的波动。</p>
<p>已从发牌重放 ${num(arms.reduce((n,[a])=>n+sample[a].checked,0))} 面采样墙和 ${num(Object.values(check.checks).reduce((n,v)=>n+v.endpoints+v.extra,0))} 个实战终局，检查模型、分片和评测来源。</p>
<p><a href="design.json">实验设计</a>　<a href="freeze.json">冻结记录</a>　<a href="sampling-check.json">采样复核</a>　<a href="verification.json">实战复核</a></p>
</section></main>
<script>
for (const [id,groups] of Object.entries({table:['test','weak','mixed'],probe:['pure','pool']})){
 const menu=document.getElementById(id);
 menu.onchange=()=>{for(const key of groups)document.getElementById(id+'-'+key).hidden=key!==menu.value};
 menu.onchange();
}
</script></body></html>`;
if(/undefined|NaN|Infinity/.test(html))throw Error('报告数据缺失');
writeFileSync(file('report.html'),html);
console.log(file('report.html'));
