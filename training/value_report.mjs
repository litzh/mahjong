// M9 报告只含聚合统计，所有图表及交互均可离线使用。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {num,f,pct,styles} from './ppo_charts.mjs';
const root=process.argv[2], read=k=>JSON.parse(readFileSync(join(root,k+'.json'),'utf8'));
const {natural:r,special:s,gate}=read('summary'), lock=read('freeze'),
    audit=read('verification'), diag=read('diagnostic'), check=read('recheck'), four=read('four');
if ([lock,audit,diag,check,four].some(x=>x.gate!==gate) || audit.changed!==r.counts.joint_changed ||
    audit.rare!==s.seats) throw Error('冻结模型与核验档案不一致');
const val=(x,n=3)=>(x>0?'+':'')+x.toFixed(n).replace('-','−');
const band=(v,n=3)=>v?'['+v.ci95.map(x=>val(x,n)).join(', ')+']':'—';
const cell=(v,n=3)=>v?val(v.mean,n)+'　'+band(v,n):'—';
const table=(columns,rows)=>`<div class="scroll"><table><thead><tr>${columns.map(h=>'<th>'+h+'</th>').join('')}</tr></thead>
<tbody>${rows.map(([name,...rest])=>'<tr><th>'+name+'</th>'+rest.map(v=>'<td>'+v+'</td>').join('')+'</tr>').join('')}</tbody></table></div>`;

function chart(c,rows,p=3) {
    const limit=Math.max(.001,...rows.flatMap(([k])=>c[k].ci95.map(Math.abs)))*1.05;
    const pos=x=>50+50*x/limit;
    return `<div class="row axis"><div>左项减右项</div><div>−${limit.toFixed(p)}<span>0</span>+${limit.toFixed(p)}</div><span>均值</span><span>95% 区间</span></div>`+
        rows.map(([key,title])=>{
            const v=c[key],[l,h]=v.ci95;
            return `<div class="row ${l>0?'up':h<0?'down':''}"><div>${title}</div>
            <div class="plot"><div class="bar" style="left:${pos(l)}%;width:${pos(h)-pos(l)}%"></div><i style="left:${pos(v.mean)}%"></i></div>
            <strong>${val(v.mean,p)}</strong><span>${band(v,p)}</span></div>`;
        }).join('');
}
const policies=[['m9','M9'],['a','A'],['m7','M7'],['m8','M8'],['l2','L2'],['joint','M7 + M9']];
const stages=[['m8','M8'],['once','单次续打'],['multi','四次平均'],['plus','再增采三癞以上'],['m9','再保守改打 · M9']];
const main=[['m9_a','M9 − A'],['m9_m7','M9 − M7'],['m9_m8','M9 − M8'],['m9_l2','M9 − L2']];
const joint=[['joint_m7','组合 − M7'],['joint_m9','组合 − M9'],['joint_a','组合 − A'],['interaction','组合交互'],['m7_a','M7 − A']];
const compare=[['multi_once','四次 − 单次'],['plus_multi','增采 − 四次'],['m9_plus','保守 − 增采']];
const errors=[['mse_multi_once','四次 − 单次'],['mse_plus_multi','增采 − 四次'],['mse_plus_m8','增采 − M8']];
function results(x,d,n) {
    const g=x.groups.all,c=x.counts;
    return `<p>${num(g.count)} 次机会中，A 选择留癞 ${num(g.a.keep)} 次。M9 收回了 ${num(c.gain_veto)} 次直接按估值改打的建议，实际改打 ${num(c.gain_changed)} 次，其中 ${num(x.up)} 次得分更高、${num(x.down)} 次更低，合计 ${val(x.net_sum,1)} 分。</p>
    ${table(['阶段','改动 A','选择留癞','相对 A 的净分差与 95% 区间'],stages.map(([k,l])=>[l,num(g[k].changed),num(g[k].keep),cell(x.ci[k+'_a'],n)]))}
    <h3>每一步改变了多少净分</h3>${chart(x.ci,compare,n)}
    <h3>哪些选择发生变化</h3>
    ${table(['条件','机会','每次相对 A 的净分差与 95% 区间'],[['two','恰好两癞'],['many','三癞及以上'],['to_keep','从杠改留'],['to_gang','从留改杠'],['changed','全部改打']].map(([k,l])=>[l,num(c['gain_'+k]),c['gain_'+k]===1?val(x.ci['gain_'+k].mean,2)+'　仅一次':cell(x.ci['gain_'+k],2)]))}
    <h3>分差预测的均方根误差 · 越低越好</h3>
    ${table(['估值器','实战原墙','另取新墙，每局面续打八次','八次平均下相对 A 收益 / 机会'],
        stages.map(([k,l])=>[l,k==='m9'?'沿用增采估值':f(x.forecast[k].rmse),
            k==='m9'?'沿用增采估值':f(d.rmse[k]),cell(d.ci['gain_'+k],2)]))}
    <p class="hint">原墙误差针对 ${num(g.count)} 个局面的单次结果。另取 ${num(d.variability.roots)} 个局面作八次续打诊断。只在同列比较，右列的收益按机会计。M9 只改变决策门槛。</p>
    <details><summary>查看模型间均方误差差值与区间</summary>
    ${table(['负值表示改善 · 分²','实战原墙','独立八次平均'],errors.map(([k,l])=>[l,cell(x.ci[k],1),cell(d.ci[k],1)]))}</details>`;
}
const cards=[[num(r.walls),'独立实战牌墙'],[num(r.seats),'参评座次'],[num(r.groups.all.count),'多癞机会'],[num(r.totals.m9.changed),'M9 改打次数']];
const outcome=v=>v.ci95[0]>0?'有正收益':v.ci95[1]<0?'有负收益':'收益方向尚不确定';
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>M9 · 何时值得改变 A 的留癞选择</title>${styles}
<style>
.row{grid-template-columns:145px 1fr 78px 173px}.row div:first-child{font-weight:600}
h3{font-size:16px;margin:22px 0 8px}.note{padding:12px 16px;background:#edf5f0;border-radius:8px;margin-bottom:12px}
header .grid b{font-size:24px}.row.axis div:first-child{font-weight:400}select{max-width:100%}
@media(max-width:720px){.row{grid-template-columns:1fr 70px 80px}.row .plot{grid-row:2;grid-column:1/3}.row>span{grid-row:3;text-align:left}.row strong{grid-row:2}.row>div:first-child{grid-column:1/4}}
</style></head><body><main>
<header><small>武汉麻将　 /　 M9　·　MAC MINI M4 PRO</small><h1>何时值得改变 A 的留癞选择</h1>
<p>对三家 L2，M9 相对 A 每副 ${val(r.ci.m9_a.mean)} 分，${outcome(r.ci.m9_a)}。与 M7 合用时，相对 M7 每副 ${val(r.ci.joint_m7.mean)} 分，${outcome(r.ci.joint_m7)}。</p>
<div class="grid">${cards.map(([v,k])=>'<div><b>'+v+'</b><small>'+k+'</small></div>').join('')}</div></header>
<section><h2>同墙四座 · 实战排名</h2>
<p class="hint">A 为原策略，M7、M8、M9 分别在 A 上单独启用。每个座位轮流替换一名 L2，全 L2 的四座净分平均为零。</p>
${table(['策略','净分 / 副','和牌率','金顶率','大和率','杠上花率','点炮率'],policies.toSorted(([a],[b])=>r.totals[b].net-r.totals[a].net).map(([k,l])=>{
    const v=r.totals[k];return [l,val(v.net),...['hu','gold','big','flower','dealt_in'].map(m=>pct(v[m]))];
}))}
<h3>配对分差 · 分 / 副</h3>${chart(r.ci,main)}
<p class="hint">每次将同墙的四座一起重抽，共 ${num(r.reps)} 次。绿、褐色分别表示区间全为正、全为负，蓝色表示区间包含零。各图横轴独立。</p>
<details><summary>查看 M7 的增量与协同</summary>${chart(r.ci,joint)}
<p>两种策略都介入的座次有 ${num(audit.overlap)} 个，其中 ${num(r.counts.interaction_seats)} 个的交互分差非零。交互等于组合相对 M7 的收益减去单独 M9 相对 A 的收益。</p></details></section>
<section><div class="head"><h2>逐步检验三项改动</h2>
<select id="mode" aria-label="选择评测范围"><option value="all">自然牌墙 · 分 / 副</option><option value="rare">三癞以上专项 · 分 / 机会</option></select></div>
<div id="all"><p class="note">净分计入所有 ${num(r.seats)} 个参评座次。预测误差和改打次数只统计 A 可达的多癞机会。</p>${results(r,diag.normal,3)}</div>
<div id="rare" hidden><p class="note">起手和首次决策时均至少三癞。${num(s.seats)} 个专项机会独立统计，不能外推为自然场收益。</p>${results(s,diag.many,2)}</div>
</section>
<section><h2>改打后换一面墙，优势还在吗</h2>
<p>对每一个实际改动 A 的起点，保持手牌和历史不变，另排 ${check.count} 种未来牌序。原墙不计入新均值。正数表示改打得分更高。</p>
${table(['来源','改打次数','原墙分差 / 次','新均值 / 次','新均值为正的起点'],
    [['dev','开发'],['natural','自然'],['special','专项']].map(([key,l])=>{
        const cases=check.cases.filter(d=>d.split===key);
        const mean=k=>cases.length?val(cases.reduce((v,c)=>v+c[k],0)/cases.length,2):'—';
        return [l,cases.length,mean('original'),mean('average'),cases.filter(c=>c.average>0).length];
    }))}
<p class="hint">改打样本少，整墙重抽的区间也可能很窄或退化到零，不能据此认定等效。重复续打只检验这些起点对牌序的敏感性。</p>
<details><summary>逐局查看改打和实际分差</summary>
${table(['墙号 / 座位','持癞','改为','预计增益','保守估计','原墙','新均值','均值标准误'],
    check.cases.map(c=>[c.wall+' / '+'ABCD'[c.seat],c.lai,c.move==='gang'?'杠':'留',val(c.point,1),
        val(c.bound,1),val(c.original,1),val(c.average,1),f(c.se)]))}</details></section>
<section><h2>独立追查 · 起手四癞</h2>
<p class="note">发现四癞改杠集中出现后，再筛 ${num(four.walls)} 面新墙，起手四癞 ${num(four.roots)} 次，首次决策仍有四癞 ${num(four.eligible)} 次。此处单位为每次机会的净分差，和自然场分开统计。</p>
<p>A 留癞 ${num(four.counts.a)} 次，M9 把其中 ${num(four.to_gang)} 次改为杠补，另有 ${num(four.to_keep)} 次从杠改留。固定杠只在首次有效机会杠补，后续仍交给 A。</p>
<h3>按每个起点的 ${four.repeats} 对续打均值比较</h3>
${chart(four.averaged,[['m9_a','M9 − A'],['m8_a','M8 − A'],['gang_a','固定杠 − A'],['m9_m8','M9 − M8'],['m9_gang','M9 − 固定杠'],['gang_keep','固定杠 − 固定留']],2)}
<details><summary>查看同一批原墙单次结果</summary>
${table(['比较','原墙分差与 95% 区间'],[['m9_a','M9 − A'],['m8_a','M8 − A'],['gang_a','固定杠 − A'],['m9_gang','M9 − 固定杠']].map(([k,l])=>[l,cell(four.original[k],2)]))}</details></section>
<section><h2>四次续打与保守修正</h2>
<p>每个起点保留原墙，再重排三次余墙。每次用相同未来比较留和杠。分差均为留减杠，每个起点计一票。</p>
${table(['训练来源','局面数','两边都赢过','原墙分差标准差','四次平均标准差'],[[lock.noise,'原始局面'],[lock.rare_noise,'新增三癞以上']].map(([d,l])=>[l,num(d.roots),pct(d.flip/d.roots),f(d.single_sd),f(d.average_sd)]))}
<p>同层增采后每个起点权重为 ${lock.weight.toFixed(4)}。按局面分层重抽 ${num(lock.draws)} 次，估计改打比 A 多得多少分。点估计和重抽的第 10 百分位都超过 ${lock.margin} 分才改打。</p>
<details><summary>开发集门槛选择</summary>${table(['门槛 / 分','改打次数','相对 A 总净分','每次机会增益'],lock.scores.map(v=>[v.margin+(v.margin===lock.margin?'　选中':''),num(v.changed),val(v.net,1),val(v.per_case)]))}</details>
<p class="hint">复核了每个策略前 ${num(audit.prefix_each)} 个座次、全部 ${num(audit.changed)} 个单独或组合改打座次及 ${num(audit.rare)} 个专项机会。批量推理口径一致，单行推理出现差异的座次有 ${num(audit.scalar_seats)} 个。</p>
<small>权重 SHA-256　<code>${gate}</code></small></section>
</main><script>
const mode=document.getElementById('mode');
function show(){for(const id of ['all','rare'])document.getElementById(id).hidden=mode.value!==id}
mode.addEventListener('change',show);show();
</script></body></html>`;
if (/NaN|undefined|Infinity/.test(html)) throw Error('报告数值不完整');
writeFileSync(join(root,'report.html'),html);
