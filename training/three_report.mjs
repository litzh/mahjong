// 仅使用聚合统计。报告内置脚本和样式，离线可切换原墙、重复续打及不同对照。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {num,pct,f,styles} from './ppo_charts.mjs';
const root=process.argv[2],read=name=>JSON.parse(readFileSync(join(root,name+'.json'),'utf8'));
const fileHash=name=>createHash('sha256').update(readFileSync(join(root,name))).digest('hex');
const lock=read('freeze'),design=read('design'),replay=read('replay');
if (fileHash('gate.pt')!==lock.gate || fileHash('design.json')!==lock.design || replay.gate!==lock.gate) throw Error('M10 冻结结果已变化');
const keys=['natural','three','four'];
const data=keys.map(key=>{
    const s=read(key+'-summary'),v=read(key+'-verification');
    if (s.gate!==lock.gate || v.gate!==lock.gate || v.changed!==s.report.counts.gain_changed ||
        v.predictions!==s.predictions || s.predictions!==fileHash(key+'-predictions.npz')) throw Error('核验结果不匹配');
    return {...s,verify:v};
});
const [natural,three,four]=data.map(s=>s.report);
const sign=(x,p=3)=>(x>0?'+':'')+x.toFixed(p).replace('-','−');
const band=(v,p)=>v?'['+v.ci95.map(n=>sign(n,p)).join(', ')+']':'—';
const cell=(v,p=2)=>v?sign(v.mean,p)+'　'+band(v,p):'—';
const table=(cols,rows)=>`<div class="scroll"><table><thead><tr>${cols.map(c=>'<th>'+c+'</th>').join('')}</tr></thead>
<tbody>${rows.map(([title,...rest])=>'<tr><th>'+title+'</th>'+rest.map(v=>'<td>'+v+'</td>').join('')+'</tr>').join('')}</tbody></table></div>`;
function chart(ci,rows,p=3,prefix=''){
    const list=rows.map(([k,label])=>[ci[prefix+k],label]).filter(([v])=>v);
    const limit=Math.max(.001,...list.flatMap(([v])=>v.ci95.map(Math.abs)))*1.07;
    const pos=x=>50+50*x/limit;
    return `<div class="row axis"><div>左项减右项</div><div>−${limit.toFixed(p)}<span>0</span>+${limit.toFixed(p)}</div><span>分差</span><span>95% 区间</span></div>`+
    list.map(([v,l])=>{
        const [lo,hi]=v.ci95;
        return `<div class="row ${lo>0?'up':hi<0?'down':''}"><div>${l}</div>
        <div class="plot"><div class="bar" style="left:${pos(lo)}%;width:${pos(hi)-pos(lo)}%"></div><i style="left:${pos(v.mean)}%"></i></div>
        <strong>${sign(v.mean,p)}</strong><span>${band(v,p)}</span></div>`;
    }).join('');
}
const panel=(id,labels,views)=>`<div class="chooser"><select aria-label="选择比较范围" data-switch="${id}">${labels.map((v,i)=>'<option value="'+i+'">'+v+'</option>').join('')}</select></div>${views.map((v,i)=>'<div data-panel="'+id+'" '+(i?'hidden':'')+'>'+v+'</div>').join('')}`;
const names=[['m10','M10'],['m7','M7'],['a','A'],['m8','M8'],['m9','M9'],['l2','L2']];
const baseCompare=[['m10_m7','M10 − M7'],['m10_a','M10 − A'],['m10_m8','M10 − M8'],['m10_m9','M10 − M9'],['m10_l2','M10 − L2']];
const addCompare=[['m10_m7','M10 − M7'],['only_four_m7','只加四癞 − M7'],['only_three_m7','只加三癞 − M7'],['m10_m7m8','M10 − (M7 + M8)'],['m10_m7m9','M10 − (M7 + M9)'],['interaction','与 M7 的交互']];
const specialCompare=[['m10_m7','M10 − M7'],['gang_m7','固定杠 − M7'],['keep_m7','固定留 − M7'],['gang_keep','固定杠 − 固定留'],['m10_m7m8','M10 − (M7 + M8)'],['m10_m7m9','M10 − (M7 + M9)'],['interaction','与 M7 的交互']];
const decision=lock.margin===null?'三癞继续沿用 M7':'三癞改打门槛 '+lock.margin+' 分';
const cards=[[num(natural.walls),'独立自然墙'],[num(natural.seats),'参评座次'],[num(natural.counts.gain_changed),'M10 改动 M7'],[sign(natural.ci.m10_m7.mean,4),'相对 M7 · 分 / 副']];
function special(r,k){
    const more=k==='three'?[['raw16_m7','三癞原始建议 − M7']]:[];
    const c=r.counts;
    return `<p>起手和第一次有效留杠机会均为${k==='three'?'三':'四'}癞，共 ${num(r.seats)} 个起点。M7 原本留 ${num(r.totals.m7.keep)} 次，M10 从留改杠 ${num(c.gain_to_gang)} 次，从杠改留 ${num(c.gain_to_keep)} 次。</p>
    ${panel(k,[r.futures+' 对续打均值','仅原墙'],['','original_'].map(pre=>chart(r.ci,[...specialCompare,...more],2,pre)))}
    <p class="hint">固定杠和固定留都保留 M7，仅改变首次选择。下表将每个起点的 ${r.futures} 对结算先取均值，再按起点等权计分。</p>
    ${table(['策略','改动 M7','净分 / 机会','和牌率','金顶率','点炮率'],[['m10','M10'],['m7','M7'],['m7m8','M7 + M8'],['m7m9','M7 + M9'],['gang','固定杠'],['keep','固定留']].map(([key,l])=>{
        const v=r.totals[key];return [l,num(v.changed),sign(v.net,2),pct(v.hu),pct(v.gold),pct(v.dealt_in)];
    }))}
    <details><summary>按 A 的原始动作拆分</summary>${table(['A 原始动作','机会数','杠减留及 95% 区间'],[['留',r.totals.m7.keep,cell(r.ci.gang_keep_a_keep)],['杠',r.seats-r.totals.m7.keep,cell(r.ci.gang_keep_a_gang) ]])}</details>`;
}
const noise=lock.noise,counts=replay.counts;
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>M10 · 三癞判断与四癞首次杠补</title>${styles}
<style>
.row{grid-template-columns:180px 1fr 80px 175px}.row>div:first-child{font-weight:600}
.note{padding:12px 18px;background:#edf5f0;border-radius:9px;margin-bottom:12px}
h3{font-size:16px;margin:20px 0 8px}.chooser{margin:14px 0;text-align:right}
select{max-width:100%}.number{color:#087159;font-weight:bold}
@media(max-width:720px){.row{grid-template-columns:1fr 70px 80px}.row .plot{grid-row:2;grid-column:1/3}.row>span{grid-row:3;text-align:left}.row strong{grid-row:2}.row>div:first-child{grid-column:1/4}}
@media print{.chooser{display:none}}
</style></head><body><main>
<header><small>武汉麻将　/　M10　·　MAC MINI M4 PRO</small><h1>三癞怎样选，四癞要不要先杠</h1>
<p>以 A + M7 为基线。起手及首次决策均有四癞时直接杠补，${decision}。每副最多改变一次留杠动作。</p>
<div class="grid">${cards.map(([v,l])=>'<div><b>'+v+'</b><small>'+l+'</small></div>').join('')}</div></header>
<section><h2>自然场 · 对三家 L2</h2>
<p class="note">M10 相对 M7 的原墙分差为 <strong>${cell(natural.ci.m10_m7,4)}</strong> 分 / 副。三癞和四癞专项只看符合条件的局面，两项收益不能直接相加。</p>
<p class="hint">每面墙四座轮换。M7、M8、M9 分别在 A 上单独启用。无机会或未改打的座次也计入平均。</p>
${table(['策略','净分 / 副','和牌率','金顶率','大和率','杠上花率','点炮率'],names.map(([k,l])=>{
    const v=natural.totals[k];return [l,sign(v.net,4),...['hu','gold','big','flower','dealt_in'].map(q=>pct(v[q]))];
}))}
${panel('natural',['与五个基线比较','都保留 M7 时的增量'],[chart(natural.ci,baseCompare,4),chart(natural.ci,addCompare,4)])}
<p class="hint">${num(natural.reps)} 次整墙配对重抽。每张图横轴独立，绿、褐表示区间全为正、全为负，蓝色表示包含零。交互为 M10 相对 M7 的增量减去关闭 M7 时相对 A 的增量。</p>
<p class="note">自然场有 ${num(natural.counts.gain_three)} 个起手三癞且触发仍三癞的机会、${num(natural.counts.gain_four)} 个对应的四癞机会。实际改打 ${num(natural.counts.gain_changed)} 次，原墙总分变化 ${sign(natural.net_sum,1)}。改打很少时区间会退化，不能据此确认等效。</p></section>
<section><h2>四癞专项 · 分 / 机会</h2>
<p class="note">四癞 M10 和固定杠是同一策略。保留 M7 后，杠相对留的分差为 ${cell(four.ci.gang_keep)} 分，关闭 M7 后为 ${cell(four.ci.gang_keep_without_m7)} 分。</p>
${special(four,'four')}</section>
<section><h2>三癞专项 · 分 / 机会</h2>${special(three,'three')}
<h3>训练时多次续打的效果</h3>
${table(['训练标签','训练分差标准差','测试预测误差 ↓','直接按预测改打','相对 M7 分 / 机会与 95% 区间'],[1,4,16].map(n=>[n+' 对',f(noise.sd[n]),f(three.rmse[n]),num(three.totals['raw'+n].changed),cell(three.ci['raw'+n+'_m7'])]))}
<p class="hint">同一个三癞回归模型分别用前 1、4、16 对分差的平均值训练，测试时统一对照独立起点的 16 对均值。预测误差为均方根误差，恒预测零的误差为 ${f(three.rmse.zero)} 分。</p>
<h3>什么牌型值得留三癞</h3>
<p class="hint">下表计算留减杠，正值偏向留癞。各行条件可以重叠，均在决策前可见，分组仅作探索。</p>
${table(['条件','符合的起点','符合时留减杠','其余起点留减杠'],
    [['shanten','留癞的向听数更低'],['bonus','将癞或风癞'],['opened','已经开口'],['dealer','本家坐庄'],['predict','模型预测留更好']].map(([k,l])=>{
        const key='hold_'+k+'_';return [l,three.counts[key+'yes'],cell(three.ci[key+'yes']),cell(three.ci[key+'no'])];
    }))}</section>
<section><h2>三批开发墙 · ${decision}</h2>
<p>每批至少 ${design.min_fold} 次改打，合计至少 ${design.min_total} 次。每批剔除最大正收益后，至少两批仍为正。校正四个候选后，合并收益的单侧下界也要大于零。无候选通过时三癞保持原策略。</p>
${table(['门槛','三批改打次数','去最大收益后为正','每次机会增量','校正下界','入选'],lock.scores.map(v=>[v.margin+' 分',v.folds.map(q=>q.changed).join(' / '),v.stable+' / 3',sign(v.gain,2),sign(v.lower,2),lock.margin===v.margin?'是':'—']))}
<details><summary>逐批开发集收益</summary>${table(['门槛','开发批次','样本','改打','分 / 机会','去最大收益后合计'],lock.scores.flatMap(v=>v.folds.map(q=>[v.margin+' 分',q.key,num(q.n),q.changed,sign(q.gain,2),sign(q.trimmed,2)])))}</details></section>
<section><h2>回到自然场 · 多次续打复查</h2>
<p>对自然评测中的三癞、四癞分别配对续打 16、32 次，计入原墙。换算到全部座次，M10 相对 M7 每副 ${cell(replay.ci.m10_m7,4)} 分。该复查和原墙有重叠，不参与选型。</p>
${table(['起手 → 首次决策','起点','正式改打','杠减留，分 / 机会','直接用三癞模型相对 M7'],[['start3','三 → 三'],['later3','不足三 → 三'],['from4','四 → 三'],['start4','四 → 四'],['later4','不足四 → 四']].map(([k,l])=>[l,num(counts[k].n),counts[k].swaps,cell(replay.ci[k+'_gang_keep']),cell(replay.ci[k+'_raw'])]))}
<p class="hint">中途摸成三癞仅作诊断。若把同一门槛也用到这批局面，会改变 ${counts.later3.threshold_swaps} 次选择，平均相对 M7 为 ${cell(replay.ci.later3_threshold)} 分 / 机会。少量起点的区间不宜用于推断。</p></section>
<section><h2>复核记录</h2>
${table(['采集组','有效起点或座次','每起点未来数','采集秒数'],[['训练',lock.train.eligible,16,lock.train.seconds],...Object.values(lock.dev).map((x,i)=>['开发 '+(i+1),x.eligible,x.reps,x.seconds]),...data.map((x,i)=>[['自然','三癞','四癞'][i],x.report.seats,x.report.futures,x.stats.seconds])].map(([k,n,r,t])=>[k,num(n),r,f(t)]))}
<p>从发牌起实打核对了自然场每种策略前 ${data[0].verify.prefix_each} 座次，并逐一复跑 M10 自然场 ${data[0].verify.checked} 个三癞以上座次和 ${three.seats+four.seats} 个专项起点。报告只含聚合统计。</p>
<small>权重 SHA-256　<code>${lock.gate}</code></small></section></main>
<script>
for(const selector of document.querySelectorAll('[data-switch]')){
 const panels=document.querySelectorAll('[data-panel="'+selector.dataset.switch+'"]');
 const show=()=>panels.forEach((p,i)=>p.hidden=i!==Number(selector.value));
 selector.addEventListener('change',show);show();
}
</script></body></html>`;
if (/NaN|undefined|Infinity/.test(html)) throw Error('存在无效统计量');
writeFileSync(join(root,'report.html'),html);
