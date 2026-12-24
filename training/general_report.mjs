// MC200Pro 上可离线查阅的实验记录。所有数据来自校验后的整场或诊断汇总。
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {num,styles} from './ppo_charts.mjs';
const root=process.argv[2], file=k=>join(root,k),read=k=>JSON.parse(readFileSync(file(k+'.json'),'utf8'));
const hash=k=>createHash('sha256').update(readFileSync(file(k))).digest('hex');
const design=read('design'), train=read('train/done'),dev=read('dev/done'),probe=read('probe/done');
const lock=read('freeze'),diag=read('diagnostic'),ev=read('evaluation'),audit=read('verification');
const sets=[['test','三家 L2 · 主评测'],['weak','三家 L1'],['mixed','L1、L2、L3']];
const scores=sets.map(([k])=>read(k+'-summary'));
if([train,dev,probe,lock,diag,ev,...scores].some(s=>s.design!==hash('design.json')) ||
   lock.model!==hash('model.pt') || [diag,ev,...scores].some(s=>s.freeze!==hash('freeze.json')) ||
   audit.evaluation!==hash('evaluation.json') || diag.source!==hash('probe/done.json') ||
   lock.hashes.train!==hash('train/done.json') || lock.hashes.dev!==hash('dev/done.json') ||
   scores.some((s,i)=>s.source!==hash(sets[i][0]+'/done.json')||
                         s.source!==audit.checks[sets[i][0]].source||
                         s.summary.walls!==design.splits[sets[i][0]][1]||s.summary.seats!==4*s.summary.walls))
    throw Error('报告与模型、复核或评测数据不一致');
const primary=scores[0].summary, q=diag.summary;
const sign=(v,n=3)=>(v>0?'+':'')+v.toFixed(n).replace('-','−');
const pct=v=>(v*100).toFixed(3)+'%';
const cell=(c,n=3)=>c?sign(c.mean,n)+'　['+c.ci95.map(x=>sign(x,n)).join(', ')+']':'—';
const tab=(head,rows)=>'<div class="scroll"><table><thead><tr>'+head.map(k=>'<th>'+k+'</th>').join('')+
    '</tr></thead><tbody>'+rows.map(([name,...values])=>'<tr><th>'+name+'</th>'+values.map(v=>'<td>'+v+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>';
const policies={m12:'M12 全部动作',hu:'M12 只改和牌',nonhu:'M12 只改其他动作',blind_hu:'去除和牌专用信息 · 只改和牌',m11:'M11',m7:'M7',a:'模型 A',l2:'L2'};
const kinds={discard:'只可舍牌',response:'不可和的响应',other:'含杠等其他选择',hu:'可和牌'};
function plot(rows){
  const limit=1.06*Math.max(.001,...rows.flatMap(([k,v])=>v.ci95.map(Math.abs)));
  const x=t=>50+50*t/limit;
  return '<div class="row axis"><div>整场增量</div><div>−'+limit.toFixed(2)+'<span>0</span>+'+limit.toFixed(2)+'</div><span>分 / 副</span><span>双侧 95% 区间</span></div>'+
  rows.map(([title,v])=>{
    const [l,h]=v.ci95;
    return `<div class="row ${l>0?'up':h<0?'down':''}"><div>${title}</div><div class="plot">
    <div class="bar" style="left:${x(l)}%;width:${x(h)-x(l)}%"></div><i style="left:${x(v.mean)}%"></i>
    </div><strong>${sign(v.mean)}</strong><span>[${sign(l)}, ${sign(h)}]</span></div>`;
  }).join('');
}
function board([key,title],i){
 const s=scores[i].summary,c=s.ci,st=read(key+'/done'),z=s.cases;
 return `<div id="board-${key}" ${i?'hidden':''}>
 <p class="hint">${title}　·　${num(s.walls)} 面新墙　·　${num(s.seats)} 参评座次　·　${(st.seconds/60).toFixed(2)} 分钟　·　${((st.n-st.resumed)/st.seconds).toFixed(1)} 面墙/秒</p>
 ${tab(['策略','净分/副','和牌率','金顶率','大和率','点炮率'],Object.entries(policies).map(([k,name])=>{
  const v=s.totals[k];return [name,sign(v.net,4),pct(v.hu),pct(v.gold),pct(v.big),pct(v.dealt_in)]}))}
 <h3>同一面墙四座配对 · M12 相对各基线</h3>
 ${plot(['m11','m7','a','l2','hu'].map(k=>['相对 '+policies[k],c['m12_'+k]]))}
 <h3>自主过和检验</h3>
 <p>仅允许模型改变和牌决定时，在 ${num(z.small.n)} 次合格小和中放弃 ${num(z.chosen_small.n)} 次，其中与 M7 同意 ${num(z.both.n)} 次。全部动作开放时，M12 实际放弃小和 ${num(z.actual_small_pass.n)} 次。</p>
 ${tab(['只改和牌的策略','过小和次数','相对 A 整场增量及 95% 区间'],[
 ['M7',num(z.seven.n),cell(c.m7_a)],['M12 只计合格小和',num(z.chosen_small.n),cell(c.hu_small)],
 ['去除和牌专用信息，只计合格小和',num(z.blind_small.n),cell(c.blind_small)],
 ['合格小和全部放弃',num(z.small.n),cell(c.always_small)],['M12 只计其他和牌',num(z.chosen_large.n),cell(c.hu_other)]])}
 <p class="hint">完整 M12 每副至多改 A 一次。若先改了舍牌或响应，后续按 A 打完。因此这里另外沿用 A 的轨迹测量和牌选择。</p>
 <details><summary>看单次过和的实际收益和交集</summary>
 ${tab(['小和机会','起点数','得分增加','得分降低','过减和 / 次与 95% 区间'],
 Object.entries({chosen_small:'模型选择过',chosen_claim:'其中接炮',chosen_draw:'其中自摸',both:'与 M7 同时过',only_m7:'只有 M7 过',only_model:'只有模型过',decline:'模型选择立即和，假设过'}).map(([k,name])=>[name,num(z[k].n),num(z[k].wins),num(z[k].losses),cell(c['wait_'+k],2)]))}</details>
 <h3>全部动作开放后，收益来自哪些选择</h3>
 ${tab(['首次改动','座次','预计分差/次','每次实际分差及 95% 区间','对全部座次贡献及 95% 区间'],
 Object.entries(kinds).map(([k,name])=>[name,num(s.changes[k].n),s.changes[k].predicted==null?'—':sign(s.changes[k].predicted,2),cell(c[k+'_conditional'],2),cell(c[k+'_gain'],4)])
 .concat([['chi_pass','5_9','响应中吃改过'],['peng_pass','6_9','响应中碰改过']].map(([k,move,name])=>
 [name,num(s.moves[move]?.n??0),'—',cell(c[k+'_conditional'],2),cell(c[k+'_gain'],4)])))}
 <p>在含杠等其他选择中，有 ${num(s.moves['2_1']?.n??0)} 次把单张杠补改成了单张杠不补，合计 ${sign(s.moves['2_1']?.total??0,0)} 分。这一项按动作类型统计，可能涉及不同的皮子或癞子。</p>
 <p class="hint">M12 在 ${num(s.actual_changed)} 个座次改打，覆盖 ${pct(s.actual_changed/s.seats)}。同时考虑较早的其他动作会挤掉部分过和机会。相对只改和牌版本，每副净增 ${cell(c.m12_hu)} 分。</p></div>`;
}
const cards=[[num(train.walls),'训练墙'],[num(train.roots),'配对起点'],[num(train.pairs),'续打对数'],[num(primary.seats),'主评测座次']];
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>M12 · 通用动作价值学习</title>${styles}
<style>
.row{grid-template-columns:175px 1fr 78px 175px}.grid b{font-size:23px}select{max-width:100%}
h3{font-size:16px;margin:22px 0 10px}
aside{background:#ecf5ef;border-radius:10px;padding:14px 16px;margin:12px 0}
aside.neutral{background:#f3f6f7}aside.down{background:#fff1ed}details{padding:6px 0}
@media(max-width:720px){.row{grid-template-columns:1fr 65px 78px}.row>div:first-child{grid-column:1/4}.row>span{text-align:left}.grid b{font-size:20px}}
</style></head><body><main><header><small>武汉麻将　/　M12　·　MAC MINI M4 PRO</small>
<h1>通用动作价值学习</h1>
<p>在同一个真实局面尝试两个选择，用结算分差学习何时改变 A 的首选。训练、续打与 M12 决策均不读取 M7 和 M11 的判断。</p>
<div class="grid">${cards.map(([val,key])=>'<div><b>'+val+'</b><small>'+key+'</small></div>').join('')}</div></header>
<section><h2>两个独立问题</h2>
${[['能否学会有收益的过小和','hu_small','只允许改和牌决定，合格小和相对 A 的贡献'],
 ['完整 M12 能否超过 M11','m12_m11','开放所有候选类别后，M12 减 M11']].map(([title,k,explain])=>{
 const c=primary.ci[k], [lo,hi]=c.ci95;
 return `<aside class="${lo>0?'up':hi<0?'down':'neutral'}"><b>${title}　·　${lo>0?'观察到正收益':hi<0?'观察到负收益':'证据不足'}</b><br>${explain}为 ${cell(c,4)} 分/副。</aside>`
}).join('')}
<p class="hint">正式比较固定三家 L2。分母包含所有参评座次，按整墙有放回重抽 ${num(design.draws)} 次。双侧 95% 区间只反映这一批固定模型的牌墙抽样误差。各分组作诊断。</p></section>
<section><div class="head"><h2>自然场实战</h2><select id="table" aria-label="其余三家">${sets.map(([k,l])=>'<option value="'+k+'">'+l+'</option>').join('')}</select></div>
${sets.map(board).join('')}</section>
<section><h2>独立分支诊断</h2>
<p>${num(probe.walls)} 面新墙，${num(q.roots)} 个起点。每个起点先平均原墙与重排余墙的分差。下表按该类全部采样机会平均，未改打计零。</p>
${tab(['机会类别','起点','采纳备选','M12 每次增量及 95% 区间','门槛设为零时'], Object.entries({...kinds,small:'其中合格小和',nonhu:'合并非和牌',consensus:'B1、C1 一致改打',eat_to_pass:'吃改过候选'}).map(([k,label])=>[label,num(q.groups[k].n),num(q.groups[k].full.take),cell(q.ci[k+'_full'],2),cell(q.ci[k+'_full_zero'],2)]))}
<p class="hint">这里的起点经过分层抽样。每墙可能同时有一个普通决策和一个和牌决策，分支均值不能直接代替上方的整场收益。</p></section>
<section><h2>训练与复核</h2>
${tab(['采集','面墙','起点','续打对数','分钟','面墙/秒','对/秒'],[['训练',train],['开发',dev],['独立诊断',probe]].map(([l,s])=>[l,num(s.walls),num(s.roots),num(s.pairs),(s.seconds/60).toFixed(2),(s.walls/s.seconds).toFixed(2),(s.pairs/s.seconds).toFixed(2)]))}
${tab(['估值器','开发集选型','输入维数','改打门槛（分）','拟合选型用时（秒）'],[['共享模型',lock.full],['去掉专用信息',lock.blind]].map(([l,s])=>[l,s.kind,s.features,s.margin,s.seconds.toFixed(2)]))}
<p>候选来自 A 次选、B1 和 C1 一致的替代动作或训练时的均匀探索。能和时比较立即和与继续打。能过就提交过，自摸无过牌按钮时用 L2 对普通舍牌重新排名。模型只学是否采纳候选。</p>
<p>完整模型可使用本座可见的和额和静态和张等信息。对照同时移除这些信息、派生量和已知和额偏置，改用统一尺度并独立选门槛。</p>
<p class="hint">每次分歧均按真实引擎打到结束。独立单路径复核 ${num(Object.values(audit.checks).reduce((s,r)=>s+r.endpoints+Object.values(r.extra).reduce((p,v)=>p+v,0),0))} 个策略座次，通过结算比对。</p>
<small>模型 SHA-256　<code>${lock.model}</code></small></section></main>
<script>
const menu=document.getElementById('table');
function show(){for(const opt of menu.options)document.getElementById('board-'+opt.value).hidden=opt.value!==menu.value}
menu.addEventListener('change',show);show();
</script></body></html>`;
if (/NaN|undefined|Infinity/.test(html)) throw Error('报告存在错误值');
writeFileSync(file('report.html'),html);
