// M6 的离线报告。可在验证进行时生成进度版，缺少结果时不推算对战成绩。
import {existsSync,readFileSync} from 'node:fs';
import {join} from 'node:path';
import {num,f,pct,signed,styles,intervalChart} from './ppo_charts.mjs';

const root=process.argv[2],read=name=>JSON.parse(readFileSync(join(root,name+'.json'),'utf8'));
const plan=read('plan'), dev=read('validation');
const result=existsSync(join(root,'summary.json'))?read('summary'):null;
const keys=['b1','c1','b2','c2','b3','c3'],fresh=keys.slice(2);
const names={l2:'三家 L2',weak:'三家 L1',mixed:'L1 / L2 / L3',model:'A / B1 / C1'};
const seeds=plan.seeds.map(x=>x[0]);
const duration=x=>Math.floor(Math.round(x)/60)+' 分 '+Math.round(x)%60+' 秒';
const ci=t=>signed(t.mean_delta)+'　['+t.ci95.map(signed).join(', ')+']';
const timeRows=result?.training || Object.fromEntries(fresh.filter(k=>existsSync(join(root,k,'training.json'))).map(k=>[k,read(k+'/training').total]));
const sum=fn=>fresh.reduce((v,k)=>v+(timeRows[k]?fn(timeRows[k]):0),0);
const cv=keys.reduce((v,k)=>v+dev[k].length,0);
if(result && (cv!==48 || sum(t=>t.hands)!==400000))throw Error('验证或训练数据不全');
const table=(head,rows)=>`<div class="scroll"><table><thead><tr>${head.map(x=>'<th>'+x+'</th>').join('')}</tr></thead>
<tbody>${rows.map(row=>'<tr><th>'+row[0]+'</th>'+row.slice(1).map(x=>'<td>'+x+'</td>').join('')+'</tr>').join('')}</tbody></table></div>`;
const shot=rows=>rows.reduce((a,b)=>a.score>=b.score?a:b);
const stage=keys.map(k=>[k.toUpperCase(),seeds[k[1]-1],dev[k].length+'/8',...(!dev[k].length?['—','—','—']: [
  num(shot(dev[k]).hands),signed(shot(dev[k]).score),dev[k].length===8?signed(dev[k].at(-1).score):'—'])]);
const metrics=['两类桌平均分差','三家 L2 · 分差','三家 L1 · 分差','三家 L2 · 金顶率','三家 L1 · 金顶率','三家 L1 · 和牌率','留最后一皮','持多癞改舍普通牌','有和未报','与 A 选牌不同'];
function point(r){
  const q=r.probe;
  return [r.score,r.l2.delta,r.weak.delta,100*r.l2.gold,100*r.weak.gold,100*r.weak.hu,
          100*q.b_keep_pi/q.keep_pi,100*q.b_keep_lai/q.keep_lai,100*q.b_skip_hu/q.skip_hu,100*q.changed/q.decisions];
}
const series=Object.fromEntries(keys.map(k=>[k,dev[k].map(point)]));
const initialStage=Math.min(...keys.map(k=>dev[k].length).filter(Boolean))-1;
function holdout(){
 if(!result)return '';
 const {scenes:s}=result;
 const groups=Object.keys(names);
 const tests=groups.map(k=>[names[k],'C − B',{...s[k].intervals.cb,samples:s[k].walls}]);
 const main=s.l2.intervals;
 const total=groups.reduce((z,k)=>z+s[k].games,0);
 const breakdown=groups.map(k=>{
   const cells=s[k], ints=cells.intervals;
   return [names[k],...[1,2,3].map(i=>signed(ints['cb'+i].mean_delta)),f(cells.seed_sd.cb),ci(ints.new_cb)];
 });
 const arms=['a','b1','b2','b3','c1','c2','c3','l2'];
 const armRows=arms.map(k=>[k.toUpperCase(),...groups.map(g=>signed(s[g].metrics[k].net))]);
 const rateRows=arms.map(k=>{
   const a=s.l2.metrics[k],b=s.weak.metrics[k];
   return [k.toUpperCase(),pct(a.hu),pct(a.gold),pct(a.dealt_in),pct(b.hu),pct(b.gold)];
 });
 const primary=[['B − A',main.b_a],['C − A',main.c_a],['B − L2',main.b],['C − L2',main.c],
                ['新增 B 均值 − 原 B',main.b_new],['新增 C 均值 − 原 C',main.c_new]];
 return `<section><h2>混合池是否比纯自博弈更强？</h2>
 <p>每一对先固定相同的训练种子和牌墙，比较终点 C 与 B，再对三对取平均。正值表示 C 净分更高。主评测为三家 L2，其他对手用于复核。</p>
 ${intervalChart(tests)}
 <p class="hint">共 ${num(total)} 副保留评测。圆点为平均分差，线段为逐项 95% 区间。每墙先平均四个座次，三个训练配对共用同一组墙重抽 ${num(result.resamples)} 次。区间只衡量固定模型的牌墙抽样误差。</p>
 <h3>三个训练配对的 C − B</h3>
 ${table(['其余三家','第 1 对','第 2 对','第 3 对','三对标准差','仅新增两对 · 均值及区间'],breakdown)}
 <small>标准差描述三次训练的结果差异。训练墙也随种子改变。三对样本不足以可靠估算未来训练的胜出概率。</small></section>
 <section><h2>每副平均净分</h2>
 ${table(['模型',...Object.values(names)],armRows)}
 <small>数值为目标座位的实际净分。最后一列固定 A、原 B 和原 C 为对手，轮换被测座位。L2 行是相同条件下的公共基准。</small>
 <details><summary>三家 L2 桌上的配对差和 95% 区间</summary>
 ${table(['比较对象','平均分差及区间'],primary.map(([k,x])=>[k,ci(x)]))}
 <small>B、C 均为各自三次训练的平均。新增均值只取第 2、3 次训练。</small></details>
 <details><summary>和牌、金顶与点炮</summary>
 ${table(['模型','L2 桌和牌率','金顶率','点炮率','L1 桌和牌率','金顶率'],rateRows)}
 <small>各项比例都以全部参评座次为分母。</small></details></section>`;
}
function selection(){
 if(!result)return '';
 const s=result.scenes, rows=[];
 for(const k of ['l2','weak']){
  const i=s[k].intervals;
  for(const m of ['b','c'])rows.push([names[k],m.toUpperCase(),signed(i[m].mean_delta),
    signed(i[m+'_selected'].mean_delta),ci(i[m+'_gain'])]);
 }
 return `<section><h2>开发集选出的快照能否提高净分？</h2>
 ${table(['其余三家','方法','终点 − L2','所选快照 − L2','所选快照 − 终点及 95% 区间'],rows)}
 <small>每轮训练只按开发集选出一个版本，再在两组保留墙上与自身终点逐墙作差。各方法均等权平均三个训练种子。选中终点时直接复用同一场评测。</small></section>`;
}
const test=result?.scenes.l2.intervals.cb;
const colors=['#154e67','#8f3b27','#187e91','#c86621','#6a48a4','#a94879'];
const probe=dev.a[0].probe;
console.log(`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>武汉麻将 · M6 训练稳定性</title>${styles}<style>
header{background:#16384b}h3{font-size:16px;margin:22px 0 6px}table{margin:10px 0}details+details{margin-top:9px}
#curve{height:280px}.legend{display:grid;grid-template-columns:repeat(6,1fr);gap:6px;margin:12px 0}
.legend label{cursor:pointer;padding:6px 8px;background:#f3f6f7;border-radius:6px;border-top:3px solid var(--series)}
.legend input{accent-color:var(--series)}.legend b{display:block;color:var(--series)}
#forest .row{border-color:#ebefeb}.row{grid-template-columns:130px 70px 1fr 70px 165px}
@media(max-width:720px){.legend{grid-template-columns:repeat(3,1fr)}.row{grid-template-columns:1fr 66px 64px}#curve{height:225px}}
</style></head><body><main>
<header><small>武汉麻将　/　M6　·　${result?'留出评测完成':'训练进度快照'}</small>
<h1>纯自博弈与混合池的三次配对</h1>
<p>${test?'三家 L2 桌上，C 减 B 为 '+ci(test)+' 分 / 副。':'进度版只展示已完成的开发集验证。正式结论将在新牌墙上检验。'}</p>
<div class="grid"><div><b>${num(sum(t=>t.hands))}</b><small>新增训练副数</small></div>
<div><b>${num(sum(t=>t.learning))}</b><small>新增学习决策</small></div>
<div><b>${cv} / 48</b><small>快照验证</small></div>
<div><b>${test?signed(test.mean_delta):'—'}</b><small>主评测 · C − B</small></div></div>
</header>
<section><h2>如何读这些模型编号</h2><p>A 是冻结的 L2 模仿模型。B 采用纯自博弈，C 采用混合对手池。B1 与 C1 来自前两轮实验，B2、C2、B3、C3 都重新从 A 开始。每个编号对应同一批训练墙和同一个训练种子。</p></section>
${holdout()}
<section><div class="head"><h2>每 12,500 副的开发集验证</h2><select id="metric" aria-label="选择指标">${metrics.map((m,i)=>`<option value="${i}">${m}</option>`).join('')}</select></div>
<div class="legend">${keys.map((k,i)=>`<label style="--series:${colors[i]}"><input type="checkbox" checked value="${k}"> ${k.toUpperCase()}<b id="val${k}"></b></label>`).join('')}</div>
<canvas id="curve" aria-label="各模型的八次验证"></canvas><input type="range" id="slider" min="0" max="7" value="${Number.isFinite(initialStage)?initialStage:0}" aria-label="验证阶段">
<output id="focus"></output><p class="hint">勾选模型、切换指标或拖动滑块。灰色虚线是 A。分差按本座相对 L2 的每副净分计算。三家 L2 用 128 面固定墙，三家 L1 用 64 面固定墙。开发集用于选型，局部峰值可能来自抽样波动。</p>
<details><summary>留牌和过和的统计口径</summary><p>四家 A 打过 512 面固定新墙，用得到的 ${num(probe.decisions)} 个非强制决策比较所有模型。持癞仅余一皮、可杠皮补牌且可舍普通牌时，记录改舍普通牌的比例，共 ${num(probe.keep_pi)} 次机会。持多癞可杠癞补牌时同样统计，共 ${num(probe.keep_lai)} 次机会。两者均要求不可和。可和未报共观察 ${num(probe.skip_hu)} 个机会。指标都依据最大概率首选动作。</p></details>
<h3>开发集选型记录</h3>${table(['模型','训练种子','验证轮次','所选副数','所选均分差','终点均分差'],stage)}
<small>按两类桌的平均分差选取最高版本。若并列，取较早版本。每个终点都保留并单独评测。</small></section>
${selection()}
<section><h2>训练速度</h2>
${table(['版本','副数','用时','副 / 秒','学习决策','学习决策 / 秒'],keys.filter(k=>timeRows[k]).map(k=>{
 const t=timeRows[k];return [k.toUpperCase(),num(t.hands),duration(t.elapsed_s),f(t.hands_s),num(t.learning),f(t.learning_s)];
}))}
<small>原 B1、C1 分别单独训练。本次新增四组分两条队列并行，独立 CPU 进程同步验证。单组用时含采样、回放、更新和写盘，各组的时间有重叠。</small>
<details><summary>复核依据与模型摘要</summary><p>学习位每四副轮换，单个训练种子内 B、C 的学习位和牌墙一致。模型按最高分合法动作评测，L2 按规则策略抽选。正式结果固定使用 10 万副终点，开发集选型作为补充。</p>
${keys.filter(k=>dev[k].length===8).map(k=>'<code>'+k.toUpperCase()+'　'+dev[k].at(-1).checkpoint+'</code><br>').join('')}</details></section>
</main>
<script>
const rows=${JSON.stringify(series)}, base=${JSON.stringify(point(dev.a[0]))}, colors=${JSON.stringify(colors)};
const el=id=>document.getElementById(id), c=el('curve'), slider=el('slider'), menu=el('metric');
const labels=[...document.querySelectorAll('.legend input')];
function draw(){
 const ctx=c.getContext('2d'), w=c.clientWidth, h=c.clientHeight, d=devicePixelRatio||1;
 c.width=w*d;c.height=h*d;ctx.scale(d,d);
 const m=+menu.value, ix=+slider.value;
 const active=labels.filter(x=>x.checked).map(x=>x.value);
 const values=[base[m],...active.flatMap(k=>rows[k].map(r=>r[m]))];
 const pad=Math.max((Math.max(...values)-Math.min(...values))*.1,.2);
 const lo=Math.min(...values)-pad, hi=Math.max(...values)+pad;
 const tx=i=>54+(w-74)*i/7, ty=x=>16+(h-49)*(hi-x)/(hi-lo);
 const fmt=x=>x===undefined?'—':x.toFixed(2)+(m>2?'%':'');
 ctx.font='12px system-ui';ctx.fillStyle='#52666d';ctx.strokeStyle='#dce3df';
 for(let i=0;i<5;i++){
  const v=lo+(hi-lo)*i/4,y=ty(v);
  ctx.beginPath();ctx.moveTo(52,y);ctx.lineTo(w-18,y);ctx.stroke();ctx.fillText(v.toFixed(1),2,y+4);
 }
 ctx.textAlign='center';
 for(let i=0;i<8;i++)ctx.fillText((i+1)*1.25,tx(i),h-9);
 ctx.strokeStyle='#677a7e';ctx.setLineDash([5,4]);ctx.beginPath();ctx.moveTo(52,ty(base[m]));ctx.lineTo(w-18,ty(base[m]));ctx.stroke();ctx.setLineDash([]);
 ctx.fillStyle='#a8b7b8';ctx.fillRect(tx(ix),10,1,h-37);
 labels.forEach((input,j)=>{
   const k=input.value;el('val'+k).textContent=input.checked?fmt(rows[k][ix]?.[m]):'—';
   if(!input.checked)return;
   ctx.lineWidth=2;ctx.fillStyle=ctx.strokeStyle=colors[j];
   ctx.beginPath();rows[k].forEach((r,i)=>ctx.lineTo(tx(i),ty(r[m])));ctx.stroke();
   rows[k].forEach((r,i)=>{ctx.beginPath();ctx.arc(tx(i),ty(r[m]),i===ix?5:2.6,0,2*Math.PI);ctx.fill()});
 });
 el('focus').textContent=((ix+1)*1.25)+' 万副　·　A 基线 '+fmt(base[m])+'　·　横轴单位为万副';
}
c.onpointermove=e=>{slider.value=Math.round((e.offsetX-54)/(c.clientWidth-74)*7);draw()};
labels.forEach(input=>input.onchange=draw);window.onresize=menu.onchange=slider.oninput=draw;draw();
</script></body></html>`);
