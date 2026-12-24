// 读取完成的分片、冻结记录和墙级统计，离线查看三个种子。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {num,styles} from './ppo_charts.mjs';
const root=process.argv[2],file=p=>join(root,p),read=k=>JSON.parse(readFileSync(file(k+'.json'),'utf8'));
const hash=p=>createHash('sha256').update(readFileSync(file(p))).digest('hex');
const plan=read('design'),lock=read('freeze'),arena=read('evaluation'),sample=read('sampling-check');
const checks=read('verification'),probe=read('diagnostic'),diag=probe.summary;
const coverage=read('coverage');
const boards={test:'三家 L2', weak:'三家 L1',mixed:'L1、L2、L3'},keys=Object.keys(boards);
const seeds=plan.spec.seeds.map(String),variants=['',...seeds];
const labels={a:'模型 A',m7:'M7',m11:'M11',m12:'M12',pure:'M13-A',pool:'M13-B',l2:'L2',
              base:'M14 对照',style:'M14 风格'};
const tables=keys.map(k=>read(k+'-summary')),totals=tables.map(t=>t.summary);
const splitNames={history:'风格识别',train:'训练',cal:'校准'};
const training=seeds.map(s=>Object.fromEntries(Object.keys(splitNames).map(k=>[k,read(s+'/'+k+'/done')])));
if([lock,arena,sample,probe,coverage,...tables].some(t=>t.design!==hash('design.json'))||
 [probe,arena,coverage,...tables].some(t=>t.freeze!==hash('freeze.json'))||
 [checks,...tables].some(t=>t.eval!==hash('evaluation.json'))||
 probe.source!==hash('probe/done.json')||checks.sampling!==hash('sampling-check.json')||
 seeds.some(s=>Object.keys(splitNames).some(k=>lock[s].sources_sha[k]!==hash(s+'/'+k+'/done.json'))||
   ['reader','base','style'].some(k=>lock[s].models[k]!==hash(s+'/'+k+'.pt'))||
   sample[s].source!==lock[s].sources_sha.train||
   ['train','cal'].some(k=>coverage[s][k].source!==lock[s].sources_sha[k]))||
 keys.some((k,i)=>tables[i].source!==hash(k+'/done.json')||checks.checks[k].source!==tables[i].source||
    totals[i].n!==plan.splits[k][1]||totals[i].seats!==4*totals[i].n||totals[i].draws!==plan.draws))
 throw Error('冻结记录、核验记录或来源不符');
for (const t of totals){
 for(const arm of ['style','base']){
  const avg=seeds.reduce((sum,s)=>sum+t.totals[arm+s].net,0)/seeds.length;
  if(Math.abs(t.totals[arm].net-avg)>1e-9)throw Error('种子平均有误');
 }
 for(const right of ['base','pool','pure']){
  const c=t.ci['style_vs_'+right];
  if(c.walls!==t.n||Math.abs(c.mean-t.totals.style.net+t.totals[right].net)>1e-9)
    throw Error('配对分母或均值错误');
 }
}
const f=(v,d=2)=>v==null?'—':v.toFixed(d).replace('-','−');
const sign=(v,d=3)=>(v>0?'+':'')+f(v,d),pct=v=>f(v*100)+'%';
const band=(v,d=3)=>v?sign(v.mean,d)+' ['+v.ci95.map(x=>sign(x,d)).join(', ')+']':'—';
const table=([head,...rows])=>'<div class="scroll"><table><thead><tr>'+head.map(h=>'<th>'+h+'</th>').join('')+'</tr></thead><tbody>'+
  rows.map(([a,...row])=>'<tr><th>'+a+'</th>'+row.map(x=>'<td>'+x+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>';
const md=([h,...rows])=>[h,h.map((_,j)=>j?'---:':'---'),...rows].map(r=>'| '+r.join(' | ')+' |').join('\n');
const headline=['三家 L2','三家 L1','L1、L2、L3'];
const averages=[['平均净分，分/副',...headline],...Object.keys(labels).map(k=>[labels[k],...totals.map(t=>f(t.totals[k].net,4))])];
const gaps=[['配对差及 95% 区间',...headline],...['pool','pure','base','m11','m12','m7','a','l2'].map(k=>
 ['M14 风格 − '+labels[k],...totals.map(t=>band(t.ci['style_vs_'+k]))])];
const bySeed=[['种子','桌型','对照净分','风格净分','风格 − 对照','风格 − M13-A','风格 − M13-B'],
 ...seeds.flatMap(s=>totals.map((t,i)=>[s,headline[i],f(t.totals['base'+s].net,3),f(t.totals['style'+s].net,3),
 ...['base'+s,'pure','pool'].map(k=>sign(t.ci['style'+s+'_vs_'+k].mean))]))];
const detailKeys=['pure','pool','base','style'];
const changes=[['桌型','策略','改打率','预计/次','实际/次','高估量及 95% 区间','过小和贡献/副','杠补转普通舍牌贡献/副'],
 ...totals.flatMap((t,i)=>detailKeys.map(a=>{
   const d=t.details[a];
   return [headline[i],labels[a],pct(d.all.rate),sign(d.all.pred,2),sign(d.all.actual,2),band(t.ci[a+'_bias'],2),
       sign(d.small.gain),sign(d.to_discard.gain)];
 }))];
const effects=[['对照项','桌型','过小和贡献差','其他动作贡献差','合计'],
 ...['pool','pure','base'].flatMap(a=>totals.map((t,i)=>['风格 − '+labels[a],headline[i],...['_small','_rest',''].map(b=>band(t.ci['style_vs_'+a+b],2))]))];
const phases={first:'第 1 次',early:'第 2～4 次',middle:'第 5～9 次',late:'第 10 次起',all:'全部'};
const recognition=[['本家决策','样本','多数类基线','四分类准确率','弱桌 AUC','弱桌召回率','L2 误判为弱桌','弱桌 Brier 分数'],
 ...Object.entries(phases).map(([phase,title])=>{
 const rows=seeds.map(s=>diag.readers[s][phase]),avg=k=>rows.reduce((v,r)=>v+r[k],0)/rows.length;
 return [title,num(rows[0].n),pct(avg('majority')),pct(avg('accuracy')),f(avg('weak_auc'),3),
         pct(avg('weak_recall')),pct(avg('false_weak')),f(avg('weak_brier'),3)]})];
const subsets={all:'全部',first:'旧策略首改',different:'非共同首改',standard:'三家 L2',weak:'三家 L1',
               standard_small:'三家 L2 合格小和',weak_small:'三家 L1 合格小和'};
const accuracy=[['共同起点','数量',...detailKeys.map(k=>labels[k]),'风格减对照的均方误差差值及 95% 区间'],
 ...Object.entries(subsets).map(([k,l])=>{const g=diag.groups[k];return [l,num(g.n),...detailKeys.map(n=>f(g.models[n].rmse)),band(diag.ci[k+'_vs_base'],1)]})];
const sampling=[['种子','均不改','相同首改','仅 A 组改','仅 B 组改','双方不同时间改','其余可和起点','随机决策起点'],
 ...seeds.map(s=>{const q=sample[s];return [s,...[q.neither,q.same,q.pure_only,q.pool_only,q.different_times,...q.sources.slice(4)].map(num)]})];
const times=[['种子','行为采集秒','训练采集秒','训练墙/秒','配对续打/秒','校准采集秒','识别器拟合秒','对照拟合秒','风格拟合秒'],
 ...training.map(({history:h,train:t,cal:c},i)=>{
 const s=seeds[i],m=lock[s],rate=(t.n-t.resumed)/t.seconds;
 return [s,...[h.seconds,t.seconds,rate,rate*t.pairs/t.n,c.seconds,m.style_seconds,m.base.seconds+m.base.cal_seconds,
    m.style.seconds+m.style.cal_seconds].map(x=>f(x))]})];
const speed=[['桌型','墙数','参评座次','实战秒','墙/秒'],...keys.map((k,i)=>{
 const t=read(k+'/done');return [headline[i],num(t.n),num(4*t.n),f(t.seconds),f((t.n-t.resumed)/t.seconds)]})];
const shifts=[['种子','改普通舍牌的训练起点','打特殊牌不补的训练起点','其中随机探索','不补的校准起点','常规桌改为不补次数','常规桌不补贡献/副'],
 ...seeds.map(s=>{
   const {train,cal}=coverage[s],v=totals[0].details['style'+s].no_draw;
   return [s,num(train.to_discard.count),num(train.no_draw.count),num(train.no_draw.sources[5]),
           num(cal.no_draw.count),num(v.n),sign(v.gain)]})];
const exported={averages,gaps,bySeed,changes,effects,recognition,accuracy,sampling,times,speed,shifts};
if(process.argv.includes('--tables')){
 console.log(JSON.stringify(Object.fromEntries(Object.entries(exported).map(([k,t])=>[k,md(t)]))));
 process.exit(0);
}
const selector=(id,options)=>'<select aria-label="'+(id==='board'?'对手桌型':'训练种子')+'" id="'+id+'">'+
 options.map(([v,l])=>'<option value="'+v+'">'+l+'</option>').join('')+'</select>';
const panel=(t,b,s)=>{
 const left='style'+s;
 const deltas=['pool','pure','base'+s,'m11'].map(k=>[labels[k]||'M14 对照',t.ci[left+'_vs_'+k]]);
 const radius=Math.max(1,...deltas.flatMap(([,r])=>r.ci95.map(Math.abs)))*1.05;
 const pos=x=>50+50*x/radius;
 const rows=deltas.map(([l,v])=>{
 const [lo,hi]=v.ci95;
 return `<div class="diff ${lo>0?'up':hi<0?'down':''}"><div>减 ${l}</div>
 <div class="plot"><div class="bar" style="left:${pos(lo)}%;width:${pos(hi)-pos(lo)}%"></div><i style="left:${pos(v.mean)}%"></i></div>
 <strong>${band(v,2)}</strong></div>`}).join('');
 return `<div id="view-${b}-${s||'mean'}" hidden>
 <p class="hint">${boards[b]}　·　${num(t.n)} 面墙　·　${num(t.seats)} 个参评座次　·　${s?'种子 '+s:'三轮策略均值'}</p>
 ${table([['策略','净分/副','和牌率','金顶率','大和率','杠上花率','点炮率'],...Object.entries(labels).map(([k,l])=>{
 const v=t.totals[['style','base'].includes(k)?k+s:k];
 return [l,sign(v.net),...[v.hu,v.gold,v.big,v.flower,v.dealt_in].map(pct)]
 })])}
 <h3>风格模型的配对净分差</h3>${rows}
 <p class="hint">横线为整墙重抽的 95% 区间，圆点是均值。虚线左侧表示风格模型落后。</p>
 <details><summary>展开各类首次改打的收益分解</summary>
 ${table([['首次改打','M13-A','M13-B','M14 对照','M14 风格'],...Object.entries({discard:'仅舍牌',response:'不可和的响应',other:'其他含杠',hu:'可和时继续',
 small:'其中合格小和',to_discard:'单张杠补转普通舍牌',no_draw:'单张杠补转不补'}).map(([k,l])=>[l,...['pure','pool','base'+s,'style'+s].map(a=>{
 const v=t.details[a][k];return pct(v.rate)+'　'+sign(v.gain)
 })])])}
 <p class="hint">每格为占所有参评座次的比例及相对模型 A 的每副贡献。前四类互斥，后面三行是其中的细分。</p></details>
 </div>`;
};
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>M14 · 对手风格与动作价值</title>${styles}
<style>
h3{font-size:17px;margin:22px 0 10px}a{color:var(--green)}details+details{margin-top:16px}
th,td{padding:9px 10px}tbody tr:first-child th{background:none}
.diff{display:grid;grid-template-columns:120px 1fr 190px;gap:14px;align-items:center;margin:12px 0;--tone:#506477}
.diff.up{--tone:var(--green)}.diff.down{--tone:var(--rust)}.diff strong{text-align:right;color:var(--tone);font-size:14px}
select+select{margin-left:5px}.grid{gap:14px}.grid b{font-size:25px}
@media(max-width:720px){.diff{grid-template-columns:1fr auto;gap:6px}.diff .plot{grid-row:2;grid-column:1/3}select{font-size:14px}.grid b{font-size:21px}}
</style></head><body><main>
<header><small>武汉麻将　/　M14　·　Mac mini M4 Pro</small><h1>识别对手风格能改善哪些决策？</h1>
<p>每轮在同一批局面上训练两种策略。风格模型从当前公开行为估计对手组合，对照组把这组输入固定为零。下列净分差均为三轮平均，单位为分/副。</p>
<div class="grid">${[[0,'pool','常规桌减 M13-B'],[0,'pure','常规桌减 M13-A'],[1,'pool','弱桌减 M13-B'],[1,'base','弱桌减无风格对照']].map(([i,k,l])=>'<div><small>'+l+'</small><b>'+sign(totals[i].ci['style_vs_'+k].mean)+'</b></div>').join('')}</div></header>
<section><div class="head"><h2>完整实战</h2><div>${selector('board',Object.entries(boards))}${selector('seed',[['mean','三轮平均'],...seeds.map(s=>[s,'种子 '+s])])}</div></div>
${totals.map((t,i)=>variants.map(s=>panel(t,keys[i],s)).join('')).join('')}</section>
<section><h2>同墙配对与训练波动</h2>${table(gaps)}
<p class="hint">每面墙合并四个座位和三个冻结版本，再按墙重抽 20,000 次。区间只覆盖本批评测墙的随机性。三个种子共用评测墙，均值不代表合并投票的部署模型。</p>
<details><summary>查看三次训练能否重复</summary>${table(bySeed)}</details></section>
<section><h2>从公开行动识别桌型</h2>
<p>在 ${num(plan.splits.probe[1])} 面独立诊断墙上，按模型 A 的实际打牌顺序观察三家对手。三套识别器各自预测，再平均指标。</p>
${table(recognition)}
<p class="hint">四类分别为三家 L2、三家 L1、L1/L2/L3 和三家模型 A。多数类按同一阶段决策样本计算。弱桌召回和 L2 误判使用弱桌概率大于 50% 的条件。AUC 越高、Brier 分数越低越好。</p>
<details><summary>三轮识别器的四分类混淆矩阵</summary>${seeds.map(s=>{
 const name=['三家 L2','三家 L1','L1、L2、L3','三家 A'];
 return table([['真实 / 预测 · '+s,...name],...diag.readers[s].all.matrix.map((v,i)=>[name[i],...v.map(num)])])}).join('')}</details></section>
<section><h2>动作价值是否更准确</h2><p>在相同起点上复核预测。中间四列是均方根误差，越小越好。最右列按成对的平方误差计算，负值表示风格模型更准确。</p>${table(accuracy)}
<p class="hint">分歧包括只有一个模型改打，以及同一墙上两个模型在不同时刻改打的起点。标签来自每个起点四对续打的平均净分差。</p>
<details><summary>实际选中的动作能兑现多少</summary>${table(changes)}</details>
<details><summary>过小和与其余动作的贡献</summary>${table(effects)}</details>
<details><summary>补查单张杠补的备选覆盖</summary>${table(shifts)}
<p class="hint">两类备选分别为普通舍牌与打出特殊牌不补。后者没有进入两个旧策略的首改样本，只能经随机探索进入训练。上述覆盖情况不能单独证明损失的原因。</p></details></section>
<section><h2>采样和实测速度</h2>${table(sampling)}
<p class="hint">上表中 A 组、B 组分别指 M13-A、M13-B。共同首改保留一次，异时首改两个起点都保留。最后两列按起点计，之前五列按墙计。</p>${table(times)}${table(speed)}
<p class="hint">各阶段按实际经过时间计。网络拟合包含校准，不含读取与准备样本的时间。实战沿相同前缀共享模拟，每个版本独立决定首次出手。</p>
<h3>来源与复核</h3>
<p>单路径核对 ${num(seeds.reduce((a,s)=>a+sample[s].trajectories,0))} 条采样轨迹和 ${num(Object.values(checks.checks).reduce((a,t)=>a+t.endpoints+t.extra,0))} 个实战终局。</p>
<p>${['design','freeze','evaluation','diagnostic','sampling-check','verification'].map((k,i)=>'<a href="'+k+'.json">'+['实验设计','模型冻结','评测设计','独立诊断','采样复核','实战复核'][i]+'</a>').join('　')}</p>
</section></main>
<script>
const board=document.getElementById('board'),seed=document.getElementById('seed');
function show(){for(const p of document.querySelectorAll('[id^="view-"]'))p.hidden=p.id!=='view-'+board.value+'-'+seed.value}
board.onchange=seed.onchange=show;show();
</script></body></html>`;
if(/undefined|NaN|Infinity/.test(html))throw Error('报告字段缺失');
writeFileSync(file('report.html'),html);
console.log(file('report.html'));
