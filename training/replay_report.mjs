// 读取完成的分片、冻结记录和墙级统计，离线查看三个种子。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {num,styles} from './ppo_charts.mjs';
const root=process.argv[2],file=p=>join(root,p),read=k=>JSON.parse(readFileSync(file(k+'.json'),'utf8'));
const hash=p=>createHash('sha256').update(readFileSync(file(p))).digest('hex');
const plan=read('design'),lock=read('freeze'),arena=read('evaluation'),sample=read('sampling-check');
const checks=read('verification'),probe=read('diagnostic'),diag=probe.summary;
const audit=read('audit');
const boards={test:'三家 L2',weak:'三家 L1',mixed:'L1、L2、L3'},keys=Object.keys(boards);
const seeds=plan.spec.seeds.map(String),arms=plan.spec.arms,variants=['',...seeds];
const labels={a:'模型 A',m7:'M7',m11:'M11',m12:'M12',pure:'M13-A',pool:'M13-B',l2:'L2',
              m14:'M14 风格',latest:'M15 仅最新',memory:'M15 回放',explore:'M15 回放＋探索'};
const tables=keys.map(k=>read(k+'-summary')),totals=tables.map(t=>t.summary);
const training=seeds.map(s=>({train:read(s+'/train/done'),cal:read(s+'/cal/done')}));
const contrasts=[['memory','latest'],['explore','memory'],['explore','latest']];
const ref=['pure','pool','m14'];
if([lock,arena,sample,probe,...tables].some(t=>t.design!==hash('design.json'))||
 [probe,arena,...tables].some(t=>t.freeze!==hash('freeze.json'))||
 [checks,audit,...tables].some(t=>t.eval!==hash('evaluation.json'))||
 audit.source!==tables[0].source||audit.checked!==audit.lai+audit.pi||
 audit.checked!==audit.stats[audit.focus]['2'].n||
 probe.source!==hash('probe/done.json')||checks.sampling!==hash('sampling-check.json')||
 seeds.some(s=>['train','cal'].some(k=>lock[s].sources_sha[k]!==hash(s+'/'+k+'/done.json'))||
   arms.some(k=>lock[s].models[k]!==hash(s+'/'+k+'.pt')||lock[s].stats[k].n!==plan.budget)||
   sample[s].source!==lock[s].sources_sha.train||
   sample[s].pool!==lock[s].pool||lock[s].pool!==hash(s+'/experience.npz'))||
 keys.some((k,i)=>tables[i].source!==hash(k+'/done.json')||checks.checks[k].source!==tables[i].source||
    totals[i].n!==plan.splits[k][1]||totals[i].seats!==4*totals[i].n||totals[i].draws!==plan.draws))
 throw Error('冻结、核验或来源记录不符');
const name=(k,s)=>!s?k:k==='m14'?'style'+lock[s].parent:arms.includes(k)?k+s:k;
const comparison=(t,a,b,s='')=>t.ci[name(a,s)+'_vs_'+name(b,s)];
for(const t of totals){
 for(const k of ['m14',...arms]){
  const avg=seeds.reduce((sum,s)=>sum+t.totals[name(k,s)].net,0)/seeds.length;
  if(Math.abs(t.totals[k].net-avg)>1e-9)throw Error('种子均值错误');
 }
 for(const [a,b] of [...contrasts,...arms.flatMap(k=>ref.map(r=>[k,r]))]){
  const c=comparison(t,a,b);
  if(c.walls!==t.n||Math.abs(c.mean-t.totals[a].net+t.totals[b].net)>1e-9||
    Math.abs(c.mean-seeds.reduce((sum,s)=>sum+comparison(t,a,b,s).mean,0)/seeds.length)>1e-9)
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
const gaps=[['配对差及 95% 区间',...headline],
 ...[...contrasts,...arms.flatMap(k=>ref.map(r=>[k,r]))].map(([a,b])=>
 [labels[a]+' − '+labels[b],...totals.map(t=>band(comparison(t,a,b)))])];
const bySeed=[['种子','桌型','仅最新','回放','回放＋探索','回放 − 仅最新','回放＋探索 − 回放'],
 ...seeds.flatMap(s=>totals.map((t,i)=>[s,headline[i],...arms.map(k=>f(t.totals[k+s].net,3)),
 ...contrasts.slice(0,2).map(([a,b])=>sign(comparison(t,a,b,s).mean))]))];
const changes=[['桌型','策略','改打率','预计/次','实际/次','高估量及 95% 区间','过小和率','过小和贡献/副'],
 ...totals.flatMap((t,i)=>[...ref,...arms].map(k=>{
   const d=t.details[k];
   return [headline[i],labels[k],pct(d.all.rate),sign(d.all.pred,2),sign(d.all.actual,2),band(t.ci[k+'_bias'],2),
       pct(d.small.rate),sign(d.small.gain)];
 }))];
const actions=[['三家 L2','杠补转不补率','贡献/副及区间','杠补转普通舍牌率','贡献/副及区间','不可和响应贡献/副'],
 ...['m12',...ref,...arms].map(k=>{
   const {ci,details}=totals[0],d=details[k];
   return [labels[k],pct(d.no_draw.rate),band(ci[k+'_no_draw_gain']),pct(d.to_discard.rate),band(ci[k+'_to_discard_gain']),sign(d.response.gain)];
 })];
const subsets={all:'全部',first:'M14 首改',old_only:'仅早代首改',both:'两类首改重合',random:'随机非首改',
 m12:'M12 首改',m13:'M13 首改',standard_small:'常规桌合格小和',weak_small:'弱桌合格小和',
 no_draw:'杠补转不补',to_discard:'杠补转普通舍牌'};
const accuracy=[['共同起点','数量','M14 风格','仅最新','回放','回放＋探索','回放 − 仅最新 MSE','探索组 − 回放 MSE'],
 ...Object.entries(subsets).map(([k,l])=>{const g=diag.groups[k];return [l,num(g.n),
 ...['m14',...arms].map(n=>f(g.models[n]?.rmse)),...contrasts.slice(0,2).map(([a,b])=>band(diag.ci[k+'_'+a+'_vs_'+b],1))]})];
const sampling=[['种子','三策略首改总数','合并重复','不同起点','均不改的墙','探索起点','训练续打对数'],
 ...seeds.map((s,i)=>{const q=sample[s];return [s,...[q.merged+q.unique,q.merged,q.unique,q.neither,q.sources[0],training[i].train.pairs].map(num)]})];
const coverage=[['种子','策略','不同墙数','杠补转不补','杠补转普通舍牌','合格小和','常规桌实际转不补率','常规桌实际转普通舍牌率'],
 ...seeds.flatMap(s=>arms.map(k=>{
   const d=lock[s].stats[k],v=totals[0].details[k+s];
   return [s,labels[k],...[d.walls,d.no_draw,d.to_discard,d.small].map(num),pct(v.no_draw.rate),pct(v.to_discard.rate)];
 }))];
const times=[['种子','训练采集秒','墙/秒','配对续打/秒','校准采集秒','数据准备秒','仅最新拟合秒','回放拟合秒','探索组拟合秒'],
 ...training.map(({train:t,cal:c},i)=>{
 const s=seeds[i],m=lock[s],rate=(t.n-t.resumed)/t.seconds;
 return [s,...[t.seconds,rate,rate*t.pairs/t.n,c.seconds,m.prepare,...arms.map(k=>m.fit[k].seconds+m.fit[k].cal_seconds)].map(x=>f(x))]})];
const speed=[['桌型','墙数','参评座次','实战秒','墙/秒'],...keys.map((k,i)=>{
 const t=read(k+'/done');return [headline[i],num(t.n),num(4*t.n),f(t.seconds),f((t.n-t.resumed)/t.seconds)]})];
const reverse=[['种子','策略','训练候选','校准候选','实战改打次数','频率','预计/次','实际/次','贡献/副'],
 ...seeds.flatMap(s=>arms.map(k=>{
   const v=audit.stats[k+s]['2'];
   return [s,labels[k],num(lock[s].stats[k].moves[2]),num(audit.cal[s]),num(v?.n??0),pct(v?.rate??0),
           sign(v?.pred,2),sign(v?.actual,2),sign(v?.gain??0)];
 }))];
const exported={averages,gaps,bySeed,changes,actions,accuracy,sampling,coverage,times,speed,reverse};
if(process.argv.includes('--tables')){
 console.log(JSON.stringify(Object.fromEntries(Object.entries(exported).map(([k,t])=>[k,md(t)]))));
 process.exit(0);
}
const selector=(id,options)=>'<select aria-label="'+(id==='board'?'对手桌型':'训练种子')+'" id="'+id+'">'+
 options.map(([v,l])=>'<option value="'+v+'">'+l+'</option>').join('')+'</select>';
const panel=(t,b,s)=>{
 const deltas=[...contrasts.slice(0,2),...arms.flatMap(k=>['pure','pool'].map(r=>[k,r]))].map(([a,r])=>[
   labels[a].replace('M15 ','')+' − '+labels[r].replace('M15 ',''),comparison(t,a,r,s)]);
 const radius=Math.max(1,...deltas.flatMap(([,r])=>r.ci95.map(Math.abs)))*1.05;
 const pos=x=>50+50*x/radius;
 const rows=deltas.map(([l,v])=>{
 const [lo,hi]=v.ci95;
 return `<div class="diff ${lo>0?'up':hi<0?'down':''}"><div>${l}</div>
 <div class="plot"><div class="bar" style="left:${pos(lo)}%;width:${pos(hi)-pos(lo)}%"></div><i style="left:${pos(v.mean)}%"></i></div>
 <strong>${band(v,2)}</strong></div>`}).join('');
 return `<div id="view-${b}-${s||'mean'}" hidden>
 <p class="hint">${boards[b]}　·　${num(t.n)} 面墙　·　${num(t.seats)} 个参评座次　·　${s?'M15 种子 '+s+'　/　M14 种子 '+lock[s].parent:'三轮策略均值'}</p>
 ${table([['策略','净分/副','和牌率','金顶率','大和率','杠上花率','点炮率'],...Object.entries(labels).map(([k,l])=>{
 const v=t.totals[name(k,s)];
 return [l,sign(v.net),...[v.hu,v.gold,v.big,v.flower,v.dealt_in].map(pct)]
 })])}
 <h3>同墙配对净分差</h3>${rows}
 <p class="hint">横线为整墙重抽的 95% 区间，圆点为均值。虚线左侧表示前者得分更低。前两行比较同轮不同采样方式。</p>
 <details><summary>各类首次改打的频率和贡献</summary>
 ${table([['首次改打',...[...ref,...arms].map(k=>labels[k])],...Object.entries({discard:'仅舍牌',response:'不可和的响应',other:'其他含杠',hu:'可和时继续',
 small:'其中合格小和',to_discard:'杠补转普通舍牌',no_draw:'杠补转不补'}).map(([k,l])=>[l,...[...ref,...arms].map(a=>{
 const v=t.details[name(a,s)][k];return pct(v.rate)+'　'+sign(v.gain)
 })])])}
 <p class="hint">每格给出占全部参评座次的比例及相对 A 的贡献，单位为分/副。前四类互斥，后三行为细分。</p></details>
 </div>`;
};
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>M15 · 跨代经验回放</title>${styles}
<style>
h3{font-size:17px;margin:22px 0 10px}a{color:var(--green)}details+details{margin-top:16px}
th,td{padding:9px 10px}tbody tr:first-child th{background:none}
.diff{display:grid;grid-template-columns:200px 1fr 200px;gap:14px;align-items:center;margin:12px 0;--tone:#506477}
.diff.up{--tone:var(--green)}.diff.down{--tone:var(--rust)}.diff strong{text-align:right;color:var(--tone);font-size:14px}
select+select{margin-left:5px}.grid{gap:14px}.grid b{font-size:25px}
@media(max-width:720px){.diff{grid-template-columns:1fr auto;gap:6px}.diff .plot{grid-row:2;grid-column:1/3}select{font-size:14px}.grid b{font-size:21px}}
</style></head><body><main>
<header><small>武汉麻将　/　M15　·　Mac mini M4 Pro</small><h1>保留旧经验，能减少重复犯错吗？</h1>
<p>同一轮三组各用 ${num(plan.budget)} 个起点，每个起点续打四对。先用四分之一旧样本替换当前首改，再拿四分之一起点做分层探索。下列净分差单位为分/副。</p>
<div class="grid">${[0,1].flatMap(i=>contrasts.slice(0,2).map(([a,b],j)=>'<div><small>'+['常规桌','弱桌'][i]+'　'+['回放减仅最新','探索组减回放'][j]+'</small><b>'+sign(comparison(totals[i],a,b).mean)+'</b></div>')).join('')}</div></header>
<section><div class="head"><h2>完整实战</h2><div>${selector('board',Object.entries(boards))}${selector('seed',[['mean','三轮平均'],...seeds.map(s=>[s,'种子 '+s])])}</div></div>
${totals.map((t,i)=>variants.map(s=>panel(t,keys[i],s)).join('')).join('')}</section>
<section><h2>各桌型的配对差与种子波动</h2>${table(gaps)}
<p class="hint">配对差先在每面墙内对四座和三轮取平均，再对整墙重抽 20,000 次。区间仅体现评测墙的不确定性。种子均值是各自实战后求平均，部署时没有进行投票。</p>
<details><summary>查看三个种子的成绩</summary>${table(bySeed)}</details></section>
<section><h2>旧问题是否再次出现</h2>${table(actions)}
<p class="hint">杠补转不补指从单张杠补改为打特殊牌且不补，可能换牌。频率按全部参评座次计算。贡献以模型 A 为基准，已计入触发频率。</p>
<details><summary>对应候选在训练样本中的覆盖情况</summary>${table(coverage)}</details>
<h3>事后复查 · 从普通舍牌改为单张杠补</h3>
<p>仅最新组的 152 号种子在常规桌出现大额损失。针对这个方向的 ${num(audit.checked)} 次改打，逐一从发牌重打该模型和 A，核对了 ${num(audit.lai)} 次杠癞和 ${num(audit.pi)} 次杠皮。</p>
${table(reverse)}
<p class="hint">该方向和上面的杠补转普通舍牌相反。复查只解释这轮已观察到的结果，未把异常轮排除或据此调整模型。</p>
<h3>选中动作的预测与兑现</h3>${table(changes)}
<p class="hint">每次预计与实得按改打次数加权，高估量为预计减实得。过小和贡献是摊入所有座次后的每副增益。</p></section>
<section><h2>同一局面下的动作估值</h2>
<p>在 ${num(diag.n)} 面独立诊断墙上，对 ${num(diag.roots)} 个动作对比较预测。四列模型结果为均方根误差，越低越好。末两列为均方误差之差和 95% 区间，负值表示前者更准。</p>
${table(accuracy)}<p class="hint">保留 M12、M13、M14 各自的首次改动及部分随机非首改。分组可重叠。每个起点四对续打，误差仍含结算噪声。共同起点的结果不能代替实战。</p></section>
<section><h2>采样与实测速度</h2>${table(sampling)}
<p class="hint">三个 M14 在同一决策的首次改动只占一个起点。训练分层探索按桌型和动作对抽样。每轮用同一组新墙单独校准。</p>
${table(times)}${table(speed)}
<p class="hint">各阶段以实际经过时间计，网络拟合包含独立校准。实战在策略行动相同期间共享引擎路径，首改由每个策略单独决定。</p>
<h3>来源与复核</h3>
<p>单路径核对 ${num(seeds.reduce((a,s)=>a+sample[s].trajectories,0))} 条采样轨迹和 ${num(Object.values(checks.checks).reduce((a,t)=>a+t.endpoints+t.extra,0))} 个实战终局。</p>
<p>${['design','freeze','evaluation','diagnostic','sampling-check','verification','audit'].map((k,i)=>'<a href="'+k+'.json">'+['实验设计','模型冻结','评测设计','独立诊断','采样复核','实战复核','异常复查'][i]+'</a>').join('　')}</p>
</section></main>
<script>
const board=document.getElementById('board'),seed=document.getElementById('seed');
function show(){for(const p of document.querySelectorAll('[id^="view-"]'))p.hidden=p.id!=='view-'+board.value+'-'+seed.value}
board.onchange=seed.onchange=show;show();
</script></body></html>`;
if(/undefined|NaN|Infinity/.test(html))throw Error('报告字段缺失');
writeFileSync(file('report.html'),html);
console.log(file('report.html'));
