// 只嵌入聚合统计，无需联网。
import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {num, f, pct, styles} from './ppo_charts.mjs';

const root=process.argv[2], read=k=>JSON.parse(readFileSync(join(root,k+'.json'),'utf8'));
const r=read('summary'), lock=read('freeze'), audit=read('verification'), replay=read('m3-lai');
if (lock.gate!==r.gate || audit.gate!==r.gate || audit.changed!==r.counts.joint_changed) throw Error('核验档案不匹配');
const c=r.ci, g=r.groups, t=r.totals, n=r.counts;
const sign=(x,d=2)=>(x>0?'+':'')+x.toFixed(d).replace('-','−');
const ci=(v,d=2)=>v?'['+v.ci95.map(x=>sign(x,d)).join(', ')+']':'—';
const cell=(v,d=2)=>v?sign(v.mean,d)+'　'+ci(v,d):'—';
const table=(header,rows)=>`<div class="scroll"><table><thead><tr>${header.map(h=>'<th>'+h+'</th>').join('')}</tr></thead>
<tbody>${rows.map(([name,...rest])=>'<tr><th>'+name+'</th>'+rest.map(v=>'<td>'+v+'</td>').join('')+'</tr>').join('')}</tbody></table></div>`;
function plot(rows,unit,precision,mask=k=>c[k]){
    rows=rows.filter(([k])=>mask(k));
    const lim=Math.max(.01,...rows.flatMap(([k])=>mask(k).ci95.map(Math.abs)))*1.04;
    const pos=x=>50+50*x/lim;
    return `<div class="row axis"><div>配对分差</div><div>−${f(lim)}<span>0</span>+${f(lim)}</div><span>${unit}</span><span>95% 区间</span></div>`+
        rows.map(([k,title])=>{
            const s=mask(k),[lo,hi]=s.ci95;
            return `<div class="row ${lo>0?'up':hi<0?'down':''}"><div>${title}</div>
            <div class="plot"><div class="bar" style="left:${pos(lo)}%;width:${pos(hi)-pos(lo)}%"></div><i style="left:${pos(s.mean)}%"></i></div>
            <strong>${sign(s.mean,precision)}</strong><span>${ci(s,precision)}</span></div>`;
        }).join('');
}
const groupLabels=[['eligible','全部多癞机会'],['live','杠补有未见和张'],['dry','杠补无未见和张'],
    ['two','恰好两癞'],['many','三癞及以上'],['opened','本座已开口'],['closed','本座未开口'],
    ['early','余牌超过 60 张'],['late','余牌不超过 60 张'],['m8_keep','M8 选择留'],['m8_gang','M8 选择杠'],
    ['to_keep','A 杠，M8 留'],['to_gang','A 留，M8 杠']].filter(([key])=>g[key].count);
const main=[['both','M8 + M7'],['m8','仅 M8'],['m7','仅 M7'],['a','模型 A'],['l2','L2'],['gang','有机会就杠一次'],['keep','有机会就留一次']];
const diffs=[['m8_a','仅 M8 − A'],['both_m7','组合 − M7'],['both_a','组合 − A'],['m7_a','M7 − A'],['both_m8','组合 − 仅 M8'],
    ['m8_m7','仅 M8 − M7'],['a_l2','模型 A − L2'],['m7_l2','仅 M7 − L2'],
    ['m8_l2','仅 M8 − L2'],['both_l2','组合 − L2'],['m8_vs_always_gang','仅 M8 − 固定杠']];
const indicators=[['gold','金顶率'],['hu','和牌率'],['big','大和率'],['flower','杠上花率'],['dealt_in','点炮率']];
const views=indicators.map(([key,label],i)=>`<div id="metric${i}" ${i?'hidden':''}>${table(
    ['局面','机会','留癞分支','杠癞分支',label+'差（百分点）','M8 留癞比例'],
    groupLabels.map(([k,name])=>[name,num(g[k].count),pct(g[k].hold[key]),pct(g[k].gang[key]),
        sign((g[k].hold[key]-g[k].gang[key])*100),pct(g[k].keep/g[k].count)]))}</div>`).join('');
const synergy=c.interaction.ci95[0]>0?'观察到正协同':c.interaction.ci95[1]<0?'观察到负交互':'尚不能确认协同';
const report=`<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>M8 · 留癞、杠癞与博金顶</title>${styles}
<style>
.row{grid-template-columns:158px 1fr 85px 172px}.row strong{text-align:right}.row>span{text-align:right}
header .grid b{font-size:23px}h3{font-size:16px;margin:18px 0 6px}.note{padding:13px 18px;background:#edf5f0;border-radius:8px}
@media(max-width:720px){.row{grid-template-columns:1fr 70px 80px}.row .plot{grid-row:2;grid-column:1/3}.row>span{grid-row:3;text-align:left}.row strong{grid-row:2}.row>div:first-child{grid-column:1/4}}
</style><main>
<header><small>武汉麻将　 /　 M8　·　APPLE M4 PRO</small><h1>留癞、杠癞与博金顶</h1>
<p>对三家 L2，在同一面墙上分别启用留癞、过小和、两者并用，比较本座每副净分。</p>
<div class="grid">${[[num(r.walls),'独立测试牌墙'],[num(r.hands),'参评座次'],[num(n.eligible),'A 可达多癞机会'],[num(n.changed),'单独 M8 改打次数']].map(([v,k])=>'<div><b>'+v+'</b><small>'+k+'</small></div>').join('')}</div></header>
<section><h2>整副收益</h2><p>正值表示前者领先，所有比较均包含未出现干预机会的座次。彩色短线表示整墙配对重抽的 95% 区间，蓝灰色表示区间跨零。</p>
${plot(diffs,'分 / 副',3)}
${table(['策略','净分 / 副','和牌率','金顶率','大和率','杠上花率','点炮率','过小和次数'],main.map(([k,name])=>[name,sign(t[k].net,3),...[t[k].hu,t[k].gold,t[k].big,t[k].flower,t[k].dealt_in].map(pct),num(t[k].passes)]))}
<small>后两行仅改变首次合格的多癞选择。三家对手固定，L2 基准复用同墙四家 L2 的全部座位，净分平均为零。</small></section>
<section><h2>${synergy}</h2>
<p class="note">交互收益为 <b>${cell(c.interaction,4)} 分/副</b>。先算组合减 M7，再扣除单独 M8 相对 A 的分差。</p>
<p>组合策略遇到 ${num(n.joint_eligible)} 次多癞选择，其中 ${num(n.prior)} 次由 M7 先过小和后才到达。相对 M7，组合改变了 ${num(n.joint_changed)} 次留癞动作。至少一条路径同时涉及改打与过和的有 ${n.overlap} 次。</p>
<p>实际影响交互分差的有 ${n.nonzero} 个座次，其中 ${n.positive} 个为正、${n.negative} 个为负。两策略合用后即使得分最高，也需要扣除各自独立贡献才能判断协同。</p>
<details><summary>查看动作改变对应的分差</summary>${table(['比较','改打次数','每次改打平均增益与区间'],[
    ['M8 相对 A',num(n.changed),cell(c.changed_gain)],['组合相对 M7',num(n.joint_changed),cell(c.joint_changed_gain)]])}</details>
</section>
<section><h2>同一局面，留癞和杠癞相差多少</h2>
<p>按 A 能到达的首次机会分组。分差为留癞减杠补，正值有利于留癞。留癞后仅舍一次普通牌，之后恢复 A。未见和张可能在对手手里。</p>
${plot(groupLabels.map(([k,label])=>[k,label+' · '+num(g[k].count)]),'分 / 次',2)}
<p class="hint">不同分组之间会重叠。末两行仍按留减杠计算，因此从留改为杠的实际增益应反号。小组区间是探索性结果。</p>
<h3>比较两条分支的牌型与风险</h3><select id="selector" aria-label="选择对比指标">${indicators.map(([,name],i)=>'<option value="'+i+'">'+name+'</option>').join('')}</select>${views}
<small>各项比例以组内全部机会为分母。金顶、大和与杠上花可能同时发生。点炮仅计通常点炮来源。</small></section>
<section><h2>复核 M3 的 ${replay.cases} 个局面</h2>
<p>只选杠癞补牌尚无未见和张的局面，原墙、原始责任和过水记录均保留，四家 L2 续打。这批数据未参与 M8 拟合或选型。</p>
${table(['选择','相对立即杠补（分/次）','和牌率','金顶率'],[['base','立即杠补'],['other','只留一手'],['protected','持续保护两癞']].map(([k,label])=>[label,k==='base'?'基准':cell(replay.ci[k==='other'?'once':'held']),pct(replay.rates[k].hu),pct(replay.rates[k].gold)]))}
<p>持续保护减只留一次为 ${cell(replay.ci.additional)} 分/次。保护允许有和即和，并在出现活杠补机会或无法继续保护时解除。</p></section>
<section><h2>训练与实打复核</h2>
${table(['数据','牌墙','可训练或参评机会','采集用时（秒）'],[['训练',lock.train,lock.train_cases],['开发',lock.dev,lock.dev_cases],['独立评测',r.test,n.eligible]].map(([name,s,m])=>[name,num(s.walls),num(m),f(s.seconds)]))}
<p>按开发集 RMSE 选中 ${lock.kind}，拟合和选型用时 ${f(lock.seconds)} 秒。保留集分差预测 RMSE 为 ${f(r.rmse)} 分。采集任务并行，用时有重叠。</p>
<p>四种策略各自在首批 ${audit.prefix_each} 个座次直接出牌，另逐桌复核 ${audit.changed} 个改打座次，采用批量推理的结果一致。未经适配的单行推理中，${audit.scalar_seats} 个改打座次出现不同的终局记录。单桌适配器将同一输入复制为两行，让 A 继续用批量矩阵运算。原评测未做回填或删局。</p>
<p class="hint">所有区间均使用 ${num(r.reps)} 次整墙重抽，仅描述固定模型在指定对手下的测试墙抽样误差。</p>
<details><summary>开发集比较与模型摘要</summary>${table(['模型','RMSE','留癞次数','改打次数','每次机会增益'],Object.entries(lock.scores).map(([k,s])=>[k,f(s.rmse),s.keep,s.changed,sign(s.gain_per_case)]))}
<code>M8　${lock.gate}<br>M7　${lock.seven}<br>A　${lock.parent}</code></details>
</section></main>
<script>const pick=document.getElementById('selector');pick.addEventListener('change',()=>{for(let i=0;i<pick.options.length;i++)document.getElementById('metric'+i).hidden=i!==pick.selectedIndex})</script></html>`;
writeFileSync(join(root,'report.html'),report);
