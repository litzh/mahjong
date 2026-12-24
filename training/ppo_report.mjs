// 离线 HTML 只嵌入汇总及轮次统计，不包含手牌或模型。
import {existsSync, readFileSync} from 'node:fs';
import {join} from 'node:path';

import {num, f, signed, pct, styles, intervalChart, trainingChart, controls} from './ppo_charts.mjs';

const root = process.argv[2], smoke = process.argv.includes('--smoke');
const read = file => JSON.parse(readFileSync(join(root, file), 'utf8'));
const {total: t, config: c, rounds} = read('training.json');
const e = read((smoke ? 'evaluation-smoke' : 'evaluation') + '/summary.json');
const a = read('audit.json');
const sensitivity = !smoke && existsSync(join(root,'evaluation/sensitivity.json'))
  ? read('evaluation/sensitivity.json') : null;
if (sensitivity && (sensitivity.checkpoints.a !== e.checkpoints.a ||
    sensitivity.checkpoints.b !== e.checkpoints.b)) throw Error('复核区间与评测权重不同');
if (a.hands !== t.hands || t.hands !== e.trained_hands ||
    e.checkpoints.a !== c.parent_sha256 || e.checkpoints.b !== a.model_sha256) {
  throw Error('轨迹核验、训练与评测的模型不一致');
}
const count = e.direct.choices;
const names = {l2: '三家 L2', mixed: 'L1 / L2 / L3', weak: '三家 L1'};
const games = e.direct.games+Object.keys(names).reduce((s, k) => s+e[k].games, 0);
const tests = [
  ['三家 L2', 'B − A', e.l2.b_a],
  ['三家 L2', 'B − L2', e.l2.b_l2],
  ['三家 L2', 'A − L2', e.l2.a_l2],
  ['三家 A', 'B − A', e.direct.b_a],
  [names.mixed, 'B − A', e.mixed.b_a],
  [names.mixed, 'B − L2', e.mixed.b_l2],
  [names.weak, 'B − A', e.weak.b_a],
  [names.weak, 'B − L2', e.weak.b_l2],
];
function compareText(model, s) {
  const [lo, hi] = s.ci95;
  if (lo<=0 && hi>=0) return 'B 与 '+model+' 的差距尚无定论';
  return 'B 的平均净分'+(lo>0 ? '高于' : '低于')+model;
}
const extra = sensitivity ? `<details open><summary>同一批墙重抽 ${num(sensitivity.resamples)} 次</summary>
<p class="hint">主评测 B − A 的原区间端点接近零。以下为追加的敏感性检查，只提高区间端点的计算精度，没有增加独立牌墙或训练种子。</p>
<div class="scroll"><table><thead><tr><th>其余三家</th><th>B − A · 95% 区间</th><th>B − L2 · 95% 区间</th></tr></thead>
<tbody>${[...Object.entries(names),['direct','三家 A']].map(([key, name])=>{
 const fmt = x => x ? '['+x.ci95.map(signed).join(', ')+']' : '—';
 return `<tr><th>${name}</th><td>${fmt(sensitivity[key].b_a)}</td><td>${fmt(sensitivity[key].b_l2)}</td></tr>`;
}).join('')}</tbody></table></div></details>` : '';
const rows = Object.entries(names).map(([key, name]) => `
  <tbody data-group="${key}">${['b','a','l2'].map(m => {
    const x=e[key][m];
    return `<tr><th>${m.toUpperCase()}</th><td>${signed(x.net)}</td>
      <td>${pct(x.hu)}</td><td>${pct(x.live)}</td><td>${pct(x.gold)}</td><td>${pct(x.dealt_in)}</td>
      <td>${f(e[key].timing[m].turn.median_us/1000)} ms</td></tr>`;
  }).join('')}</tbody>`).join('');
const fmtChoice = (k, label) => `<tr><th>${label}</th><td>${num(count[k])}</td>`+
  ['a','b'].map(m => `<td>${num(count[m+'_'+k])} <small>${count[k] ? pct(count[m+'_'+k]/count[k]) : '—'}</small></td>`).join('')+'</tr>';
const seconds = Math.round(t.elapsed_s);
console.log(`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>武汉麻将 · M4 自博弈实测</title>${styles}</head><body><main>
<header><small>武汉麻将　/　M4　·　${smoke?'流程试跑':'正式训练'}　·　单副</small>
<h1>${num(t.hands)} 副纯自博弈</h1>
<p>三家 L2 桌上，${compareText('A',e.l2.b_a)}，${compareText('L2',e.l2.b_l2)}。</p>
<div class="grid"><div><b>${Math.floor(seconds/60)} 分 ${seconds%60} 秒</b><small>训练总耗时</small></div>
<div><b>${f(t.hands_s)}</b><small>端到端副数 / 秒</small></div>
<div><b>${num(t.learning)}</b><small>学习位有效决策</small></div>
<div><b>${signed(e.l2.b_a.mean_delta)}</b><small>三家 L2 桌 · B − A 分 / 副</small></div></div></header>
<section><h2>同墙换座后的净分差</h2>
<p class="hint">A 为冻结的 L2 模仿模型，B 从 A 起步，取第 ${t.rounds} 轮终点。圆点为均值，线段为 95% 区间。正值表示左侧模型占优。</p>
${intervalChart(tests)}${extra}
<details><summary>如何解读这 ${num(games)} 副评测？</summary>
<p>主评测固定三家 L2。A、B 分别替换同一座的 L2，逐对核对公共基准。三家 A 桌直接换入一家 B，对照同墙四家 A。各组分别使用独立新墙，每墙四座取平均后，按墙有放回重抽 2,000 次。所有对局都经过回放校验。</p>
<p>全部神经网络选择最高分合法动作。辅助评测包括直接交手、混合桌和弱桌。区间为逐项区间，只反映评测牌墙的不确定性。本次只有一个训练种子。</p></details></section>
<section><div class="head"><h2>和牌与防守</h2><select id="group" aria-label="选择对手">
${Object.entries(names).map(([k,n])=>`<option value="${k}">${n}</option>`).join('')}</select></div>
<div class="scroll"><table><thead><tr><th>策略</th><th>净分 / 副</th><th>和牌率</th><th>活听率</th><th>金顶率</th><th>点炮率</th><th>回合决策中位耗时</th></tr></thead>${rows}</table></div>
<p class="hint">比率均按本座参评副数计算。活听率指整副内至少一次达到活听。耗时取评测程序中非强制的本座回合决策，包含并发等待。L2 取 B 组的基准计时。</p></section>
${trainingChart(t,c)}
<section><h2>相同局面下，动作变了多少？</h2>
<p>四家 A 到达的 ${num(count.decisions)} 个选择中，B 与 A 有 ${num(count.changed)} 次不同（${pct(count.changed/count.decisions)}）。</p>
<div class="scroll"><table><thead><tr><th>选择</th><th>机会</th><th>A</th><th>B</th></tr></thead><tbody>
${fmtChoice('skip_hu','有和未报')}${fmtChoice('keep_pi','持癞留最后一皮')}${fmtChoice('keep_lai','持多癞未杠癞，舍普通牌')}</tbody></table></div>
<p class="hint">有和未报统计所有可和局面。另两行限不能和、可杠补对应牌且有普通牌可舍的场合，统计当步舍普通牌的次数。口径与 M3 持续留牌分支不同，也不能据此推断单个动作带来的净收益。</p>
<p>在这组由 A 续打的局面上，终局净分预测误差（RMSE）为 A ${f(e.direct.rmse.a)} 分、B ${f(e.direct.rmse.b)} 分、恒猜零分 ${f(e.direct.rmse.zero)} 分。每次有效决策计一次，越低越好。</p>
<details><summary>训练数据核对和权重摘要</summary>
<p>核对 ${num(a.hands)} 副学习座次、净分守恒、合法动作和回报，${a.without_choice} 副学习位全程无选择。抽查 ${num(a.checked_policy_actions)} 条旧策略输出，选牌对数概率最大误差 ${a.max_logp_error.toExponential(2)}。轨迹 ${f(a.trajectory_bytes/2**30)} GiB。</p>
<p>训练种子 ${c.seed}，首墙 ${c.start}，每副一个轮换学习位。其余三家使用同轮更新前快照。按最终净分 ÷ ${c.point_scale} 记一次奖励。策略沿用 A 的辅助特征。</p>
<code>A SHA-256　${e.checkpoints.a}<br>B SHA-256　${e.checkpoints.b}</code></details></section></main>
${controls(rounds)}</body></html>`);
