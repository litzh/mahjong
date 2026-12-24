// 使用离线数据，图表与 M4 共享。每张表都保留模型、对手和统计单位。
import {existsSync, readFileSync} from 'node:fs';
import {join} from 'node:path';
import {num, f, signed, pct, styles, intervalChart, trainingChart, controls} from './ppo_charts.mjs';

const root=process.argv[2], smoke=process.argv.includes('--smoke');
const read=file=>JSON.parse(readFileSync(join(root,file),'utf8'));
const {total:t, config:c, rounds}=read('training.json');
const audit=read('audit.json'), e=read((smoke?'evaluation-smoke':'evaluation')+'/summary.json');
if (audit.hands!==t.hands || e.checkpoints.c!==audit.model_sha256 ||
    e.checkpoints.a!==c.parent_sha256 || !audit.pool) throw Error('权重、对手池和训练记录不匹配');
const {arenas,direct,matched,training}=e;
const groups={recent:'本轮冻结模型',rules:'L2 / L3 组合',history:'历史模型与规则',weak:'三家 L1'};
const names={l2:'三家 L2',weak:'三家 L1',mixed:'L1 / L2 / L3'};
const list=[...Object.values(arenas),...Object.values(direct)];
const sum=key=>list.reduce((v,r)=>v+r[key],0);
const time=n=>Math.floor(Math.round(n)/60)+' 分 '+Math.round(n)%60+' 秒';
const tests=[];
for(const [k,label] of Object.entries(names)) {
  for(const other of ['b','a','l2']) {
    const s=arenas[k];
    tests.push([label, 'C − '+other.toUpperCase(), {...s.intervals['c_'+other],samples:s.walls}]);
  }
}
for(const other of ['b','a']) {
  const label=other.toUpperCase();
  tests.push(['三家 '+label,'C − '+label,{...direct[other].interval, samples:direct[other].walls}]);
}
const interval=z=>signed(z.mean_delta)+'　['+z.ci95.map(signed).join(', ')+']';
const extraPath='evaluation/validation/summary.json';
const extra=!smoke && existsSync(join(root,extraPath)) ? read(extraPath) : null;
if(extra && Object.entries(extra.checkpoints).some(([key,v])=>v!==e.checkpoints[key])){
  throw Error('追加评测权重不匹配');
}
const validation=!extra?'':`<section><h2>最后 ${num(t.hands-matched.hands)} 副带来的变化</h2>
<p>用最终 C 减去第 ${matched.round} 轮快照。看到原评测的差异后，追加了 ${num(extra.l2.games+extra.weak.games)} 副独立对照。两列均以分 / 副为单位，括号中为 95% 区间。</p>
<div class="scroll"><table><thead><tr><th>其余三家</th><th>原评测</th><th>另一批新墙复核</th></tr></thead>
<tbody>${['l2','weak'].map(k=>`<tr><th>${names[k]}</th><td>${interval(extra[k].original.final_matched)}</td><td>${interval(extra[k].repeat.final_matched)}</td></tr>`).join('')}</tbody></table></div>
<small>负值表示终点净分更低。复核牌墙没有参加训练或原评测，结果单列，不用于重新选择正式版本。</small></section>`;
const delta=(k,other='b')=>arenas[k].intervals['c_'+other];
const more=(x,base)=>signed((x-base)*100)+' 个百分点';
const rates=Object.entries(names).map(([key,name])=>{
  const {metrics:m}=arenas[key];
  return `<tbody data-group="${key}">${['c','b','a','l2'].map(id=>{
    const x=m[id];
    return `<tr><th>${id.toUpperCase()}</th><td>${signed(x.net)}</td><td>${pct(x.hu)}</td>
    <td>${pct(x.gold)}</td><td>${x.win_gain==null?'—':f(x.win_gain)}</td><td>${pct(x.dealt_in)}</td><td>${pct(x.live)}</td></tr>`;
  }).join('')}<tr><td colspan="7" style="text-align:left"><small>${name} · C 相对 B 的金顶率变化为 ${more(m.c.gold,m.b.gold)}</small></td></tr></tbody>`;
}).join('');
const pairBudget=!matched?'':`<section><h2>学习量相近时，结论是否改变？</h2>
<p>B 用了 ${num(matched.target)} 条决策，完整的 C 用了 ${num(t.learning)} 条。另按决策数选出最接近 B 的整轮快照，取自第 ${matched.round} 轮，共 ${num(matched.hands)} 副、${num(matched.learning)} 条决策。选取时没有使用评测分数。</p>
<div class="scroll"><table><thead><tr><th>其余三家</th><th>最终 C − B</th><th>相近学习量的 C − B</th></tr></thead>
<tbody>${['l2','weak'].map(k=>`<tr><th>${names[k]}</th><td>${interval(delta(k))}</td><td>${interval(arenas[k].intervals.matched_b)}</td></tr>`).join('')}</tbody></table></div>
<small>两列使用相同牌墙，括号内为 95% 区间，单位为分 / 副。</small></section>`;
const choices=direct.a.choices;
const choiceRows=Object.entries({keep_pi:'持癞留最后一皮',keep_lai:'持多癞改舍普通牌',skip_hu:'可和未报'}).map(([k,label])=>{
  const r=choices[k];
  return `<tr><th>${label}</th><td>${num(r.opportunities)}</td>${['a','b','c'].map(m=>`<td>${num(r[m])} <small>${r.opportunities?pct(r[m]/r.opportunities):'—'}</small></td>`).join('')}</tr>`;
}).join('');
const primary=delta('l2');
const headline=primary.ci95[0]>0?'C 对 B 有正向收益':primary.ci95[1]<0?'C 的净分低于 B':'C 与 B 的差值区间跨过零，优势尚无定论';
console.log(`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>武汉麻将 · M5 混合对手池实测</title>${styles}
<style>header{background:#133d47}.row:nth-child(5),.row:nth-child(6),.row:nth-child(8){border-color:#ebefeb}
#forest .row:nth-child(3n+5){border-color:#97b2af} td small{color:#536969}p+div.scroll{margin-top:10px}
div.scroll+small{margin-top:10px}td[colspan]{white-space:normal}
@media(max-width:720px){.row div small{display:block;margin:0}.row span{font-size:12px}.row{grid-template-columns:1fr 55px 72px}}
</style></head><body><main>
<header><small>武汉麻将　/　M5　·　${smoke?'独立试跑':'正式训练'}　·　单副</small>
<h1>混合对手池 · ${num(t.hands)} 副</h1>
<p>三家 L2 主评测中，${headline}。三家 L1 桌上，C 相对 B 每副 ${signed(delta('weak').mean_delta)} 分。</p>
<div class="grid"><div><b>${time(t.elapsed_s)}</b><small>训练用时</small></div><div><b>${f(t.hands_s)}</b><small>端到端副数 / 秒</small></div>
<div><b>${num(t.learning)}</b><small>学习位有效决策</small></div><div><b>${signed(primary.mean_delta)}</b><small>三家 L2 桌 · C − B 分 / 副</small></div></div></header>
<section><h2>同墙四座的净分差</h2>
<p>A 是冻结的 L2 模仿模型。B 从 A 做纯自博弈，C 从 A 用混合对手池训练。L2 按原有规则策略抽选。</p>
<p class="hint">圆点为每副平均分差，线段为 95% 区间。正值表示 C 占优。最后两行是 C 直接对三家 B、三家 A 的成绩。</p>
${intervalChart(tests)}
<details><summary>这 ${num(sum('games'))} 副评测如何配对？</summary>
<p>${num(sum('walls'))} 面新墙，评测对局耗时 ${time(sum('seconds'))}。规则对手组用同墙、同庄、同座和同机器人种子，逐对核对 L2 基准一致。直接交手时，对照局由相同版本打四座，再将其中一座换成 C。模型一律取分数最高的合法动作。</p>
<p>每面墙先平均四座分差，按墙有放回重抽 ${num(e.resamples)} 次。主项为三家 L2 桌上 C 减 B。只有一个训练种子，区间反映固定模型的牌墙抽样误差，未作多重比较调整。</p></details></section>
<section><div class="head"><h2>四个策略的表现</h2><select id="group" aria-label="选择对手">
${Object.entries(names).map(([k,n])=>`<option value="${k}">${n}</option>`).join('')}</select></div>
<div class="scroll"><table><thead><tr><th>模型</th><th>净分 / 副</th><th>和牌率</th><th>金顶率</th><th>和牌时平均收益</th><th>点炮率</th><th>活听率</th></tr></thead>${rates}</table></div>
<small>各比率均以本座参评副数为分母。和牌时平均收益只计本座和牌的结算项。切换对手可查看弱桌及混合桌。</small></section>
${pairBudget}${validation}
<section><h2>对手池分配与训练吞吐</h2>
<p>三家对手按整桌抽取，学习位每四副轮换。下表只统计训练分布，训练阶段四家按策略抽样，不能用训练内的平均得分判断棋力。</p>
<div class="scroll"><table><thead><tr><th>桌型</th><th>副数</th><th>副数占比</th><th>学习决策</th><th>决策占比</th><th>条 / 副</th></tr></thead>
<tbody>${Object.entries(groups).map(([key,label])=>{const g=audit.pool.groups[key];return `<tr><th>${label}</th><td>${num(g.hands)}</td><td>${pct(g.hands/t.hands)}</td>
<td>${num(g.learning)}</td><td>${pct(g.learning/t.learning)}</td><td>${f(g.learning/g.hands)}</td></tr>`}).join('')}</tbody></table></div>
${training?`<p>同为 ${num(t.hands)} 副，B 用时 ${time(training.b.elapsed_s)}，C 用时 ${time(t.elapsed_s)}。副数吞吐变化 ${signed(100*(t.hands_s/training.b.hands_s-1))}%，学习决策吞吐变化 ${signed(100*(t.learning_s/training.b.learning_s-1))}%。</p>`:''}
<small>四座共 ${num(t.all_actions)} 条非强制决策，其中规则对手 ${num(t.robot_actions)} 条，神经网络 ${num(t.decisions)} 条。只训练指定学习位。</small></section>
${trainingChart(t,c)}
<section><h2>在相同局面上比较选牌</h2>
<p>四家 A 到达的 ${num(direct.a.decisions)} 个局面中，B 和 A 的首选动作有 ${pct(direct.a.b_changed/direct.a.decisions)} 不同，C 和 A 有 ${pct(direct.a.changed/direct.a.decisions)} 不同。</p>
<div class="scroll"><table><thead><tr><th>选择</th><th>机会</th><th>A</th><th>B</th><th>C</th></tr></thead><tbody>${choiceRows}</tbody></table></div>
<small>前两行只统计不能和、可杠补对应牌且可舍普通牌时，改舍普通牌的第一步。最后一行包含所有可报和局面。</small>
<details><summary>轨迹核验与权重 SHA-256</summary><p>${num(audit.hands)} 副均已核验学习位、对手分配、合法动作和净分，${audit.without_choice} 副学习位无选择。抽查 ${num(audit.checked_policy_actions)} 条旧策略输出。轨迹共 ${f(audit.trajectory_bytes/2**30)} GiB。</p>
${Object.entries(e.checkpoints).map(([k,v])=>`<code>${k==='matched'?'相近学习量':k.toUpperCase()}　${v}</code><br>`).join('')}</details></section></main>${controls(rounds)}</body></html>`);
