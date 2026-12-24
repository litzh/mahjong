// 单文件报告。只展示自然场与额外筛查各自的聚合统计。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {num,f,pct,styles} from './ppo_charts.mjs';

const root=process.argv[2],read=k=>JSON.parse(readFileSync(join(root,k+'.json'),'utf8'));
const hash=path=>createHash('sha256').update(readFileSync(join(root,path))).digest('hex');
const cfg=read('rule'),done=read('done'),main=read('summary'),audit=read('verification'),precision=read('precision');
const future=read('future-summary'),extra=read('opened-summary'),exceptions=read('exceptions'),s=main.summary,g=future.summary;
const c=s.counts,v=audit.totals,p=s.ci.m11_m10;
if ([done,main,future,extra,audit,exceptions,precision].some(t=>t.rule!==hash('rule.json')) ||
    precision.predictions!==main.predictions || precision.n!==s.walls || precision.mean!==p.mean ||
    future.source!==hash('future/done.json') || extra.source!==hash('opened/done.json') ||
    main.predictions!==hash('predictions.npz') || main.source!==hash('done.json') ||
    g.count!==v.critical || c.disagree!==v.disagreements || c.changed!==v.changes ||
    done.walls!==s.walls || v.n!==s.walls || s.walls!==cfg.walls || s.seats!==4*s.walls ||
    audit.records.length!==Object.keys(done.records).length ||
    audit.records.some(t=>done.records[String(t.start-cfg.start).padStart(6,'0')+'.json']?.hash!==t.hash))
    throw Error('报告来源、计数或复核记录不一致');
const sign=(x,n=4)=>(x>0?'+':'')+x.toFixed(n).replace('-','−');
const band=(v,n)=>v?'['+v.ci95.map(t=>sign(t,n)).join(', ')+']':'—';
const cell=(v,n=2)=>v?sign(v.mean,n)+'　'+band(v,n):'—';
const table=(columns,rows)=>`<div class="scroll"><table><thead><tr>${columns.map(h=>'<th>'+h+'</th>').join('')}</tr></thead><tbody>${rows.map(([title,...r])=>'<tr><th>'+title+'</th>'+r.map(t=>'<td>'+t+'</td>').join('')+'</tr>').join('')}</tbody></table></div>`;
function plot(rows,n=4){
    const limit=Math.max(.001,...rows.flatMap(([name,v])=>[...v.ci95,v.mean].map(Math.abs)))*1.05;
    const pos=x=>50+50*x/limit;
    return `<div class="row axis"><div>配对比较</div><div>−${limit.toFixed(n)}<span>0</span>+${limit.toFixed(n)}</div><span>分差</span><span>95% 区间</span></div>`+
    rows.map(([name,val])=>{
        const [lo,hi]=val.ci95;
        return `<div class="row ${lo>0?'up':hi<0?'down':''}"><div>${name}</div>
        <div class="plot"><div class="bar" style="left:${pos(lo)}%;width:${pos(hi)-pos(lo)}%"></div><i style="left:${pos(val.mean)}%"></i></div>
        <strong>${sign(val.mean,n)}</strong><span>${band(val,n)}</span></div>`;
    }).join('');
}
const levels=[0,.005,cfg.margin];
const verdict=m=>p.lower95>-m?'通过':'证据不足';
const variants=[['m11','M11 简单规则'],['m10','M10'],['m7','M7'],['a','模型 A'],['l2','L2']];
const subsets=[['start3','起手三癞'],['start3_open','　已开口'],['start3_closed','　未开口'],
    ['later3','中途摸成三癞'],['later3_open','　已开口'],['later3_closed','　未开口'],
    ['from4','起手四癞降至三癞'],['start4','起手四癞'],['later4','中途摸成四癞'],
    ['disagree','M10 与 M11 分歧']].map(([key,l])=>[l,g.groups[key]]).filter(([,v])=>v.n);
const open=extra.summary.groups.start3_open;
function describe(key){
    const fixed={m7:'沿用 M7',m10_head:'用 M10 三癞估值',gang:'固定杠',keep:'固定留'};
    if(fixed[key])return fixed[key];
    const [feature,test,move]=key.split('_');
    const conditions={open:['已开口','未开口'],better:['留癞向听更低','留癞向听不更低'],
        bonus:['将癞或风癞','其他癞'],waits:['留癞有未见和张','留癞无未见和张'],
        live:['杠补有未见和张','杠补无未见和张'],late:['余墙 ≤ 60 张','余墙 > 60 张']};
    return conditions[feature][test==='yes'?0:1]+'时'+(move==='keep'?'留':'杠');
}
const exceptionRows=[['起手三癞且已开口',exceptions.opened],['中途摸成三癞',exceptions.later]].map(([label,r])=>{
    if(!r.selected)return [label,'无合格候选','—','—','—','未通过'];
    const trial=r.discovery.arms[r.selected],confirm=r.confirm.arms[r.selected];
    return [label,describe(r.selected),sign(trial.mean.mean,2),confirm.changes+' / '+r.confirm.n,
        cell(confirm.mean),r.passed?'通过':'证据不足'];
});
const subtable=metric=>table(['本座条件','起点','M7 留','M10 留','M11 留','均值及 95% 区间'],
    subsets.map(([l,d])=>[l,num(d.n),num(d.a_keep),num(d.m10_keep),num(d.m11_keep),cell(d.ci[metric])]));
const columns=[['mean','杠减留 · 32 对均值'],['original','杠减留 · 仅原墙'],['gang_m7','固定杠减 M7'],['keep_m7','固定留减 M7'],
    ['mean_m11_m7','M11 减 M7'],['mean_m11_m10','M11 减 M10'],['pp_gold','杠减留 · 金顶百分点'],['pp_hu','杠减留 · 和牌百分点'],['pp_dealt_in','杠减留 · 点炮百分点']];
const cards=[[num(s.walls),'独立自然墙'],[num(s.seats),'参评座次'],[num(c.disagree),'M11 与 M10 分歧'],[sign(p.mean),'每副净分差']];
const rate=(done.walls-done.resumed)/done.seconds;
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>M11 · 简单杠补能否替代 M10</title>${styles}
<style>
.row{grid-template-columns:162px 1fr 87px 180px}.row>div:first-child{font-weight:600}
h3{font-size:16px;margin:20px 0 8px}.notice{margin:15px 0;padding:13px 16px;background:#ecf5ef;border-radius:10px}
#status{display:inline-block;padding:2px 10px;border-radius:7px;background:#173f3c;color:white;font-weight:600}
select{max-width:100%}header b{font-size:23px}
@media(max-width:720px){.row{grid-template-columns:1fr 70px 80px}.row .plot{grid-row:2;grid-column:1/3}.row>span{grid-row:3;text-align:left}.row strong{grid-row:2}.row>div:first-child{grid-column:1/4}}
</style></head><body><main>
<header><small>武汉麻将　/　M11　·　MAC MINI M4 PRO</small><h1>简单杠补能否替代 M10</h1>
<p>起手和首次有效选择均为三癞或均为四癞时，直接杠补一次。保留 A 选牌与 M7 过小和。M10 在起手三癞时还会判断是否值得留。</p>
<div class="grid">${cards.map(([v,l])=>'<div><b>'+v+'</b><small>'+l+'</small></div>').join('')}</div></header>
<section><div class="head"><h2>替代检验 · M11 减 M10</h2>
<select id="loss" aria-label="每副可接受的最大损失">${levels.map(m=>'<option value="'+m+'" '+(m===cfg.margin?'selected':'')+'>容忍 '+m+' 分 / 副</option>').join('')}</select></div>
<p class="notice"><span id="status">${verdict(cfg.margin)}</span>　单侧 95% 下界为 <strong>${sign(p.lower95,5)}</strong> 分 / 副，所选标准要求高于 <strong id="line">${sign(-cfg.margin,3)}</strong>。</p>
<p class="hint">采集前约定每副最多容忍损失 ${cfg.margin} 分。零容忍要求有正向优势。改变选择只做敏感性分析，不修改试验与正式判断。</p>
${plot([['正式原墙',p],['相同起点 32 对',g.whole.m11_m10]],5)}
<p>${num(c.disagree_walls)} 面牌墙上出现 ${num(c.disagree)} 次分歧，均为 M10 留、M11 杠。原墙净分有 ${c.up} 次提高、${c.down} 次降低、${c.disagree-c.nonzero} 次相同。分歧处平均 ${cell(s.ci.on_disagreements)} 分。</p>
<p class="hint">另换随机种子重抽 ${num(precision.draws)} 次，单侧下界为 ${sign(precision.lower95,5)}。去掉对 M11 最有利的一面墙，点估计为 ${sign(precision.omit_best,5)} 分 / 副。去掉最不利的一面则为 ${sign(precision.omit_worst,5)} 分 / 副。增加重抽次数不会增加分歧样本。</p>
<details><summary>每一万副的原墙结果</summary>
${table(['批次','独立墙','分歧','相对 M10 / 副','相对 M7 / 副','相对 M10 合计'],s.blocks.map((b,i)=>[i+1,num(b.walls),b.n,sign(b.m10),sign(b.m7),sign(b.total,1)]))}</details></section>
<section><h2>自然场 · 对三家 L2</h2>
<p class="hint">每面墙用四个座位轮流替换一名 L2，另打四家 L2 作为参照。自然场所有均值含未触发座次。</p>
${table(['方案','净分 / 副','和牌率','金顶率','大和率','杠上花率','点炮率'],variants.map(([k,label])=>{
const m=s.totals[k];return [label,sign(m.net),...['hu','gold','big','flower','dealt_in'].map(q=>pct(m[q]))];}))}
<h3>原墙配对净分差 · 分 / 副</h3>
${plot(variants.slice(1).map(([k,l])=>['M11 − '+l,s.ci['m11_'+k]]),5)}
<p>相对 M7，M11 只改变了 ${num(c.changed)} 个座次的动作。按这批牌墙的实际结算，整场增量为 ${cell(s.ci.m11_m7,5)} 分 / 副。同一起点做 32 对续打后估计为 ${cell(g.whole.m11_m7,5)} 分 / 副。</p>
<p class="hint">按整墙重抽 ${num(s.draws)} 次。绿、褐分别表示双侧区间全正、全负，蓝色表示区间含零。各图横轴独立。</p>
<details><summary>拆分 M7 与杠补的收益</summary>
${table(['比较','分 / 副与 95% 区间'],[['m7_a','M7 − A'],['m10_m7','M10 − M7'],['m11_start3','三癞杠补相对 M7 的整场增量'],['m11_start4','四癞杠补相对 M7 的整场增量']].map(([k,l])=>[l,cell(s.ci[k],5)]))}</details></section>
<section><div class="head"><h2>哪些局面值得例外处理</h2>
<select id="view" aria-label="比较动作或策略">${columns.map(([k,label])=>'<option value="'+k+'">'+label+'</option>').join('')}</select></div>
<p class="hint">在相同手牌与历史下，沿用 M7，先杠一次与先留一次各自续打。每个起点 32 对，含第一对原墙。默认正值支持杠，负值支持留。起手及中途摸成的组均按首次选择时的本座开口状态细分。</p>
${columns.map(([key],i)=>'<div id="view-'+key+'" '+(i?'hidden':'')+'>'+subtable(key)+'</div>').join('')}
<p>中途摸成三癞时，M10 和 M11 都沿用 M7。表中固定杠与固定留两项单独模拟了改变这一选择的结果。</p>
<h3>独立补筛 · 起手三癞且已开口</h3>
<p>另外从 ${num(read('opened/design').n)} 面自然发牌中筛查，选择 ${num(open.n)} 个起点。该组与主试验的牌墙完全分离，未混入十万副排名。</p>
${table(['样本','机会','原墙杠减留','32 对杠减留'],[['主试验',g.groups.start3_open],['独立补筛',open]].map(([l,d])=>[l,d.n,cell(d.ci?.original),cell(d.ci?.mean)]))}
<details><summary>分半复核与例外策略</summary>
${table(['分组','起点','32 对杠减留'],[['start3_open_first','起手三癞开口，前半'],['start3_open_second','起手三癞开口，后半'],['later3_first','中途三癞，前半'],['later3_second','中途三癞，后半']].map(([k,l])=>[l,g.groups[k].n,cell(g.groups[k].ci?.mean)]))}
${table(['只改变以下动作','原墙相对 M11 / 副','32 对相对 M11 / 副'],[['except_open_m7','已开口起手三癞回退 M7'],['except_open_keep','已开口起手三癞改留'],['extend_later_gang','中途三癞改杠'],['extend_later_keep','中途三癞改留']].map(([k,l])=>[l,cell(s.ci[k],4),cell(g.whole[k],4)]))}</details>
</section>
<section><h2>例外规则能否在新起点上复现</h2>
<p class="hint">分差均为候选减 M11，按符合条件的所有起点计算。起手三癞且已开口用额外样本提名、自然场复核。中途三癞按自然墙前后各五万副拆分。</p>
${table(['条件','提名动作','发现组分差','复核改打 / 起点','复核分差与 95% 区间','判断'],exceptionRows)}
<p class="hint">每组只提名一项。在不同牌墙上至少改变 ${exceptions.min_confirm} 个独立墙的动作，且区间下界大于零才通过。未满足动作条件时仍用 M11。</p></section>
<section><h2>复核与口径</h2>
<p>原墙评测${done.resumed?'本次续跑':''}用时 ${f(done.seconds/60)} 分钟，每秒 ${f(rate)} 面牌墙。直接实打每种策略首尾合计 ${num(v.prefix_each)} 个座次，并复核 ${num(v.critical)} 个三癞以上局面及全部分歧。每次都在决策前选择动作，事后核对结算。</p>
<p class="hint">正式判断只使用新墙原始结算。32 对续打复用当前真实牌局，只重排未来牌序，保留对手手牌。重复不能增加独立起点数。分组结果用于研究，未作多重比较校正。</p>
<small>冻结规则 SHA-256　<code>${main.rule}</code></small></section></main>
<script>
const loss=document.getElementById('loss'),view=document.getElementById('view');
function choose(){
 const m=Number(loss.value);
 document.getElementById('line').textContent=(m?'−':'')+m.toFixed(3);
 document.getElementById('status').textContent=${p.lower95}>-m?'通过':'证据不足';
}
function switchView(){for(const item of view.options)document.getElementById('view-'+item.value).hidden=item.value!==view.value}
loss.addEventListener('change',choose);view.addEventListener('change',switchView);choose();switchView();
</script></body></html>`;
if (/NaN|undefined|Infinity/.test(html)) throw Error('报告存在错误值');
writeFileSync(join(root,'report.html'),html);
