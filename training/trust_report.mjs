// 读取完成的分片、冻结记录和墙级统计，离线查看三个种子。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {num,styles} from './ppo_charts.mjs';
const root=process.argv[2],file=p=>join(root,p),read=k=>JSON.parse(readFileSync(file(k+'.json'),'utf8'));
const hash=p=>createHash('sha256').update(readFileSync(file(p))).digest('hex');
const plan=read('design'),lock=read('freeze'),arena=read('evaluation'),sample=read('sampling-check');
const checks=read('verification'),probe=read('diagnostic'),diag=probe.summary;
const pc=read('probe-check'),boards={test:'三家 L2',weak:'三家 L1',mixed:'L1、L2、L3'};
const keys=Object.keys(boards),tables=keys.map(k=>read(k+'-summary')),totals=tables.map(t=>t.summary);
const {spec}=plan,seeds=spec.seeds.map(String),studies=[...seeds,'stress'],arms=spec.arms;
const train=seeds.map(k=>read(k+'/done')),headers=Object.values(boards);
const fixed=read('fixed'),shifts=keys.map(k=>read(k+'-shifts'));
if([fixed,...shifts].some(v=>v.probe!==hash('probe/done.json')||v.eval!==hash('evaluation.json')||
    v.freeze!==hash('freeze.json')||!v.supplement)||shifts.some((v,i)=>v.source!==tables[i].source))
 throw Error('补充分析来源变化');
const label={a:'模型 A',l2:'L2',pure:'M13-A',pool:'M13-B',m14:'M14 风格',latest:'M15 仅最新',
  memory:'M15 回放',m15:'M15 回放＋探索',prior:'M16 上一代首改',current:'M16 当前首改',wide:'M16 当前＋探索'};
const title={prior:'上一代首改',current:'当前首改',wide:'当前＋探索',m15:'原 M15'};
const shortName=k=>title[k]||label[k],parent=s=>s?spec.parents[studies.indexOf(s)]:'m15';
const model=(a,s)=>a==='m15'?parent(s):arms.includes(a)?a+s:a;
const diff=(t,a,b,s='',suffix='')=>t.ci[model(a,s)+'_vs_'+model(b,s)+suffix];
const pairs=[['current','prior'],['wide','current'],['wide','prior'],...arms.map(a=>[a,'m15'])];
if([lock,arena,sample,probe,...tables].some(d=>d.design!==hash('design.json'))||
 [probe,arena,pc,sample,...tables].some(d=>d.freeze!==hash('freeze.json'))||
 [checks,...tables].some(d=>d.eval!==hash('evaluation.json'))||
 checks.sampling!==hash('sampling-check.json')||pc.source!==hash('probe/done.json')||probe.source!==pc.source||
 studies.some(s=>lock[s].from_model!==parent(s)||lock[s].indices!==hash(s+'/indices.npz')||
    lock[s].source!==hash((s==='stress'?'162':s)+'/done.json')||
    arms.some(k=>lock[s].models[k]!==hash(s+'/'+k+'.pt')||lock[s].counts[k].n!==lock.budget))||
 seeds.some(s=>sample[s].source!==lock[s].source)||
 keys.some((k,i)=>tables[i].source!==hash(k+'/done.json')||checks.checks[k].source!==tables[i].source||
   totals[i].n!==plan.splits[k][1]||totals[i].seats!==4*totals[i].n||totals[i].draws!==plan.draws))
 throw Error('实验设计、分片、校准器或核验记录变化');
for(const t of totals){
 for(const a of ['m15',...arms]){
  const net=seeds.reduce((v,s)=>v+t.totals[model(a,s)].net,0)/seeds.length;
  if(Math.abs(net-t.totals[a].net)>1e-9)throw Error('平均值错误');
 }
 for(const [a,b] of pairs){
  const c=diff(t,a,b);
  if(c.walls!==t.n||Math.abs(c.mean-t.totals[a].net+t.totals[b].net)>1e-9||
     Math.abs(c.mean-seeds.reduce((v,s)=>v+diff(t,a,b,s).mean,0)/seeds.length)>1e-9)
     throw Error('配对分母或均值错误');
 }
}
const f=(v,d=2)=>v==null?'—':v.toFixed(d).replace('-','−');
const sign=(v,d=3)=>(v>0?'+':'')+f(v,d),pct=v=>f(v*100)+'%';
const band=(v,d=3)=>v?sign(v.mean,d)+' ['+v.ci95.map(x=>sign(x,d)).join(', ')+']':'—';
const table=([head,...rows])=>'<div class="scroll"><table><thead><tr>'+head.map(h=>'<th>'+h+'</th>').join('')+'</tr></thead><tbody>'+
  rows.map(([a,...row])=>'<tr><th>'+a+'</th>'+row.map(x=>'<td>'+x+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>';
const md=([h,...rows])=>[h,h.map((_,j)=>j?'---:':'---'),...rows].map(r=>'| '+r.join(' | ')+' |').join('\n');
const pct3=x=>f(x*100,3)+'%';
const pp=c=>band({mean:c.mean*100,ci95:c.ci95.map(v=>v*100)},2);
const all=['m15',...arms];
const averages=[['净分/副',...headers],...Object.keys(label).map(a=>[label[a],...totals.map(t=>f(t.totals[a].net,3))])];
const gaps=[['同墙差及 95% 区间',...headers],...[...pairs,...arms.flatMap(a=>['pure','pool','m14'].map(b=>[a,b]))].map(([a,b])=>
  [shortName(a)+' − '+shortName(b),...totals.map(t=>band(diff(t,a,b)))])];
const weak=[['弱桌相对 M15','净分差/副','单侧 95% 下界','是否通过'],...arms.map(a=>{
 const v=diff(totals[1],a,'m15');
 return [shortName(a),sign(v.mean),sign(v.lower95),totals[1].preserved[a]?'通过':'未通过'];
})];
const accuracy=[['桌型','策略','改打率','预计/次','实得/次','高估/次及 95% 区间','大误差/全部座次','过小和贡献/副'],
 ...totals.flatMap((t,i)=>['pure','pool','m14',...all].map(k=>{
 const d=t.details[k],v=d.all;
 return [headers[i],shortName(k),pct(v.rate),sign(v.pred,2),sign(v.actual,2),band(t.ci[k+'_bias'],2),pct3(d.events.rate),sign(d.small.gain)];
 }))];
const bias=[['桌型','配对差','高估差及 95% 区间','大误差率差，百分点','净分差/副'],
 ...totals.flatMap((t,i)=>pairs.filter((_,j)=>j!==2).map(([a,b])=>[headers[i],shortName(a)+' − '+shortName(b),
   band(diff(t,a,b,'','_bias'),2),pp(diff(t,a,b,'','_event')),sign(diff(t,a,b).mean)]))];
const bySeed=[['桌型','校准种子','M15 原模型','上一代首改','当前首改','当前＋探索'],
 ...totals.flatMap((t,i)=>seeds.map(s=>[headers[i],s,...all.map(a=>f(t.totals[model(a,s)].net,3))]))];
const moves=['普通舍牌','不补','单张杠补','暗杠','加杠','吃','碰','点杠','和','过'];
const direction=c=>moves[Math.floor(+c/10)]+'→'+moves[+c%10];
const serious=(t,k)=>Object.entries(t.actions[k]).filter(([,v])=>v.severe);
const bad=[['常规桌种子','策略','改打率','高估/次','大误差/全部座次','严重高估方向数','最大高估方向及分数'],
 ...seeds.flatMap(s=>all.map(a=>{
 const t=totals[0],k=model(a,s),d=t.details[k],groups=serious(t,k).sort((a,b)=>b[1].bias-a[1].bias);
 return [s,title[a],pct(d.all.rate),sign(d.all.bias,2),pct3(d.events.rate),groups.length,
   groups.length?direction(groups[0][0])+' '+sign(groups[0][1].bias,2):'—'];
 }))];
const pressure=[['压力测试桌型','策略','净分/副','高估/次','大误差率','舍牌转杠补次数','其中杠癞','该方向贡献/副'],
 ...totals.flatMap((t,i)=>all.map(a=>{
 const k=model(a,'stress'),d=t.details[k];
 return [headers[i],title[a],sign(t.totals[k].net),sign(d.all.bias,2),pct3(d.events.rate),
    num(d.to_gang.n),num(d.lai.n),sign(d.to_gang.gain)];
 }))];
const probeRows=[['冻结网络','校准方式','同起点 RMSE','同起点高估/次','自己首改数','自己首改高估/次','低于两倍波动量','达到两倍波动量'],
 ...['','stress'].flatMap(s=>all.map(a=>{
 const d=diag.stats[model(a,s)];
 return [s?'异常 152':'三轮合计',title[a],f(d.same.rmse),sign(d.same.bias,2),num(d.own.n),
     sign(d.own.bias,2),sign(d.close.bias,2),sign(d.confident.bias,2)];
 }))];
const coverage=[['种子','校准组','起点数','不同墙数','普通舍牌转杠补','杠补转普通舍牌','杠补转不补','合格小和','拟合毫秒'],
 ...studies.flatMap(s=>arms.map(a=>{
 const c=lock[s].counts[a];return [s==='stress'?'压力 152':s,title[a],...[c.n,c.walls,c.moves[2],c.moves[20],c.moves[21],c.small].map(num),f(lock[s].seconds[a]*1000,1)]
 }))];
const speed=[['阶段','自然墙数','起点数','续打对数','耗时秒','墙/秒'],
 ...[...train,read('probe/done'),...keys.map(k=>read(k+'/done'))].map((t,i)=>[
  [...seeds.map(s=>'校准 '+s),'独立诊断',...headers][i],num(t.n),t.pairs?num(t.rows):'—',t.pairs?num(t.pairs):'—',f(t.seconds),f((t.n-t.resumed)/t.seconds)])];
const gate=[['原 M15 首改','校准组','新预测','波动量','预测非正','正但未过门槛','通过门槛'],
 ...Object.entries({all:'全部',standard:'常规桌',weak:'弱桌',weak_small:'弱桌合格小和'}).flatMap(([k,l])=>arms.map(a=>{
  const g=fixed.summary.main[k],d=g[a];
  return [l+' '+num(g.n),title[a],sign(d.pred,2),f(d.spread),...['negative','protected','accept'].map(m=>
    pct(d[m].rate)+' / '+sign(d[m].actual,2))];
 }))];
const impact=[['桌型','新校准组','仅旧版出手','仅新版出手','两者均出手','合计'],
 ...shifts.flatMap((s,i)=>arms.map(a=>[headers[i],title[a],
   ...['stopped','added','both'].map(k=>sign(s.summary.groups[a][k].gain)),sign(diff(totals[i],a,'m15').mean)]))];
const exposure=[['桌型','策略','改打率','大误差/全部座次','大误差/已改座次','后者相对 M15 的差，百分点'],
 ...totals.flatMap((t,i)=>all.map(k=>{
  const c=shifts[i].summary.conditional,d=t.details[k];
  if(Math.abs(c[k].mean-d.all.risk)>1e-10)throw Error('大误差分母不一致');
  return [headers[i],title[k],pct(d.all.rate),pct3(d.events.rate),pct(c[k].mean),
          k==='m15'?'参照':pp(c[k+'_vs_m15'])];
 }))];
const exported={averages,gaps,weak,accuracy,bias,bySeed,bad,pressure,probeRows,coverage,speed,gate,impact,exposure};
if(process.argv.includes('--tables')){
 console.log(JSON.stringify(Object.fromEntries(Object.entries(exported).map(([k,t])=>[k,md(t)]))));
 process.exit(0);
}
const selector=(id,options)=>'<select aria-label="'+(id==='board'?'对手桌型':'训练种子')+'" id="'+id+'">'+
 options.map(([v,l])=>'<option value="'+v+'">'+l+'</option>').join('')+'</select>';
const panel=(t,b,s)=>{
 const deltas=pairs.map(([a,r])=>[title[a]+' − '+title[r],diff(t,a,r,s)]);
 const radius=Math.max(1,...deltas.flatMap(([,r])=>r.ci95.map(Math.abs)))*1.05;
 const pos=x=>50+50*x/radius;
 const rows=deltas.map(([l,v])=>{
 const [lo,hi]=v.ci95;
 return `<div class="diff ${lo>0?'up':hi<0?'down':''}"><div>${l}</div>
 <div class="plot"><div class="bar" style="left:${pos(lo)}%;width:${pos(hi)-pos(lo)}%"></div><i style="left:${pos(v.mean)}%"></i></div>
 <strong>${band(v,2)}</strong></div>`}).join('');
 return `<div id="view-${b}-${s||'mean'}" hidden>
 <p class="hint">${boards[b]}　·　${num(t.n)} 面墙　·　${num(t.seats)} 个参评座次　·　${s==='stress'?'压力测试，冻结 M15 仅最新 152':s?'校准种子 '+s+'，原模型 '+parent(s):'三个冻结种子的平均表现'}</p>
 ${table([['策略','净分/副','改打率','预计/次','实得/次','高估/次','大误差率','过小和贡献/副'],
 ...['pure','pool','m14',...all].map(a=>{
 const k=model(a,s),d=t.details[k],v=d.all;
 return [shortName(a),sign(t.totals[k].net),pct(v.rate),sign(v.pred,2),sign(v.actual,2),sign(v.bias,2),pct3(d.events.rate),sign(d.small.gain)];
 })])}
 <h3>配对净分差与 95% 区间</h3>${rows}
 <p class="hint">圆点为均值，横线按整墙重抽。虚线左侧表示前者得分更低。前两行是预先确定的两项校准方式对比。M14 始终为三轮风格版均值。</p>
 <details><summary>不同动作与信心分组的改打率和平均高估</summary>
 ${table([['触发条件',...all.map(a=>title[a])],...Object.entries({high:'预测至少 30 分',close:'低于两倍波动量',confident:'达到两倍波动量',small:'合格小和',to_gang:'普通舍牌转杠补',lai:'其中杠癞',pi:'其中杠皮',to_discard:'杠补转普通舍牌',no_draw:'杠补转不补'}).map(([k,l])=>[l,...all.map(a=>{
 const v=t.details[model(a,s)][k];return v.n?pct3(v.rate)+'　'+sign(v.bias,2):'—'
 })])])}<p class="hint">每格先列出占所有座次的频率，再列出这些改打的平均高估分数。横杠表示无样本。</p></details>
 ${s?'<details><summary>单模型高估至少 30 分的动作方向</summary>'+all.map(a=>{
 const groups=serious(t,model(a,s));
 return '<h3>'+title[a]+'</h3>'+(groups.length?table([['动作方向','不同墙数','次数','预计/次','实得/次','高估/次','贡献/副'],...groups.map(([k,v])=>[direction(k),num(v.walls),num(v.n),sign(v.pred,2),sign(v.actual,2),sign(v.bias,2),sign(v.gain)])]):'<p>没有满足样本量和高估条件的方向。</p>')
 }).join('')+'</details>':''}
 </div>`;
};
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>M16 · 估值与校准</title>${styles}
<style>
h3{font-size:17px;margin:22px 0 10px}a{color:var(--green)}details+details{margin-top:16px}
th,td{padding:9px 10px}tbody tr:first-child th{background:none}
.diff{display:grid;grid-template-columns:210px 1fr 208px;gap:14px;align-items:center;margin:12px 0;--tone:#506477}
.diff.up{--tone:var(--green)}.diff.down{--tone:var(--rust)}.diff strong{text-align:right;color:var(--tone);font-size:14px}
select+select{margin-left:5px}.grid{gap:14px}.grid b{font-size:25px}
@media(max-width:720px){.diff{grid-template-columns:1fr auto;gap:6px}.diff .plot{grid-row:2;grid-column:1/3}select{font-size:14px}.grid b{font-size:21px}}
</style></head><body><main>
<header><small>武汉麻将　/　M16　·　Mac mini M4 Pro</small>
<h1>模型选中的动作，真能多得分吗？</h1>
<p>冻结 M15 动作网络，每组用 ${num(lock.budget)} 个起点重估校准系数。下方为三家 L2 桌平均每次改打的高估分数，正数表示预测高于实得。</p>
<div class="grid">${all.map(a=>'<div><small>'+title[a]+'</small><b>'+sign(totals[0].details[a].all.bias,2)+'</b></div>').join('')}</div></header>
<section><div class="head"><h2>完整对局</h2><div>${selector('board',Object.entries(boards))}${selector('seed',[['mean','三轮平均'],...seeds.map(s=>[s,'校准种子 '+s]),['stress','异常 152 压力测试']])}</div></div>
${totals.map((t,i)=>['',...studies].map(s=>panel(t,keys[i],s)).join('')).join('')}
<p class="hint">大误差率以所有座次为分母。发生改打、终局相对 A 亏分且预测比实际高至少 100 分时计一次。单次结算包含牌运影响。</p></section>
<section><h2>弱桌收益保留检验</h2>
<p>与原 M15 回放＋探索比较，若净分差的单侧 95% 下界高于 −${spec.weak_margin} 分/副，视为通过本轮非劣检验。</p>${table(weak)}
<p class="hint">未通过表示目前不能确认损失在预设范围内。检验使用同一批评测墙，未计入训练随机性。</p>
<h3>三类对手的平均净分</h3>${table(averages)}
<details><summary>查看各项配对差</summary>${table(gaps)}</details>
<details><summary>三个种子分别实战的结果</summary>${table(bySeed)}</details></section>
<section><h2>改打之后的高估与损失</h2>${table(accuracy)}
<p class="hint">每面墙轮换四座，在同一批墙上按三轮合计的改打次数加权估算偏差。对整墙重抽 20,000 次，每个模型分开计算分母。三轮净分取等权平均。</p>
<details><summary>偏差和大误差率降低了吗？</summary>${table(bias)}</details>
<h3>补充分析 · 如果只看实际出手呢？</h3>${table(exposure)}
<p class="hint">大误差占全部座次的比例等于改打率乘以实际改打中的大误差率。后者在各自出手的样本上计算，策略选择的局面不同。</p>
<h3>严重高估的动作方向</h3>${table(bad)}
<p class="hint">每个种子分别检查原动作与备选的方向。至少 100 面不同墙触发，平均预测比实得高至少 30 分时计入。各方向样本数不同，不能仅凭数量评优。可在上方选择单个种子查看详情。</p></section>
<section><h2>同起点与自主选择</h2>
<p>独立诊断墙上，每个起点一对原墙、三对重排余墙。每套校准器先在原 M15 的首改上比估值，再统计自己实际会第一次改打的位置。</p>${table(probeRows)}
<p class="hint">RMSE 为均方根误差，越低越好。末两列是模型自己改打时按预测相对于波动量的倍数分组后计算的平均高估。波动量是出手门槛，不能解释为胜率或赔付保证。</p></section>
<section><h2>补充分析 · 放弃了哪些机会？</h2>
<p>固定原 M15 的首改，在同一局面重新打分。最后三列分别给出占比和四对续打的实际平均增益。判断是否通过门槛时，暂不考虑新策略是否已在更早的时刻出手。</p>
${table(gate)}
<details><summary>完整实战中少出手和换时机各自的影响</summary>${table(impact)}
<p class="hint">按原 M15 和新校准组是否出手，分解两者的每副净分差。双方均出手时可能改在不同的时刻。两者都未出手时分差为零。</p></details></section>
<section><h2>压力测试 · M15 仅最新 152</h2>${table(pressure)}
<p class="hint">单独冻结旧异常网络，在新牌墙重做三种校准。主实验三轮均值不含压力组。</p></section>
<section><h2>样本覆盖与运行速度</h2>${table(coverage)}${table(speed)}
<p class="hint">采集时间包含保存分片。拟合只更新岭回归残差和重抽系数。校准起点每组相等，部分样本共用。实战沿相同动作共享模拟。</p>
<h3>复核记录</h3>
<p>核对 ${num(seeds.reduce((n,s)=>n+sample[s].trajectories,0))} 条校准轨迹、${num(pc.trajectories)} 条独立诊断轨迹与 ${num(Object.values(checks.checks).reduce((a,t)=>a+t.endpoints+t.extra,0))} 个实战终局。</p>
<p>${['design','freeze','evaluation','diagnostic','sampling-check','probe-check','verification'].map((k,i)=>'<a href="'+k+'.json">'+['实验设计','冻结记录','实战设计','独立诊断','采样复核','诊断复核','实战复核'][i]+'</a>').join('　')}</p>
</section></main>
<script>
const board=document.getElementById('board'),seed=document.getElementById('seed');
function show(){for(const p of document.querySelectorAll('[id^="view-"]'))p.hidden=p.id!=='view-'+board.value+'-'+seed.value}
board.onchange=seed.onchange=show;show();
</script></body></html>`;
if(/undefined|NaN|Infinity/.test(html))throw Error('报告字段缺失');
writeFileSync(file('report.html'),html);
console.log(file('report.html'));
