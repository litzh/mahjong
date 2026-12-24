export const num = x => x.toLocaleString('zh-CN');
export const f = x => x.toFixed(2);
export const signed = x => (x > 0 ? '+' : '') + (x && Math.abs(x)<.01 ? x.toFixed(4) : f(x));
export const pct = x => f(x*100)+'%';

export const styles = `<style>
:root{--ink:#162e35;--soft:#52666d;--line:#dce3df;--green:#09725b;--rust:#ad4423}
*{box-sizing:border-box}body{margin:0;background:#f2f4f0;color:var(--ink);font:15px/1.65 -apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif;font-variant-numeric:tabular-nums}
main{width:min(1030px,94%);margin:40px auto}header,section{padding:28px 36px;border-radius:15px;margin-bottom:16px;background:white;border:1px solid var(--line)}
header{background:#113b39;color:white;position:relative;overflow:hidden;border:0}
small,.hint{font-size:13px;color:var(--soft)}small{display:block}header small{color:#b9ded4;letter-spacing:.09em}
h1,h2,p{margin:0}h1{font-size:clamp(25px,4vw,38px);line-height:1.3;margin:10px 0}h2{font-size:21px}
p{margin-top:10px}.grid{display:grid;grid-template-columns:repeat(4,1fr);gap:18px;margin-top:26px}
.grid b{font-size:25px;line-height:1.35}.head{display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap;margin-bottom:12px}
select{font:inherit;color:var(--ink);background:#f3f6f4;border:1px solid var(--line);border-radius:7px;padding:5px 10px}
.row{display:grid;grid-template-columns:135px 70px 1fr 82px 152px;align-items:center;gap:10px;line-height:1.35;padding:8px 0;font-size:14px;--tone:#426980}
.row+.row{border-top:1px solid #ebefeb}.row:nth-child(5),.row:nth-child(6),.row:nth-child(8){border-top:1px solid #aebfba}
.row strong,.row span{text-align:right}.row span,.row small{font-size:13px;color:var(--soft)}.row strong{color:var(--tone);font-size:16px}
.up{--tone:var(--green)}.down{--tone:var(--rust)}.plot{height:28px;position:relative;background:linear-gradient(to right,#f8f1ee 50%,#ecf6f0 50%);border-radius:4px}
.plot:before{content:"";position:absolute;left:50%;border-left:1px dashed #6e807a;height:100%}
.bar,.plot i{position:absolute;background:var(--tone);height:3px;top:13px;border-radius:8px}
.plot i{width:11px;height:11px;top:9px;transform:translateX(-50%);outline:1px solid #fff}
.axis,.axis span{color:var(--soft);font-size:12px}.axis div{display:flex;justify-content:space-between}
.scroll{overflow-x:auto}table{width:100%;border-collapse:collapse;white-space:nowrap;text-align:right;font-size:14px}
th,td{padding:10px 12px;border-bottom:1px solid var(--line)}th:first-child{text-align:left}td small{display:inline-block}
thead,tbody tr:first-child th{background:#edf5f0}summary{cursor:pointer;color:var(--green)}details{margin-top:16px}
#curve{display:block;width:100%;height:200px;cursor:crosshair}#slider{width:100%;accent-color:var(--green)}output{color:var(--green);font-weight:600}
code{font-size:12px;overflow-wrap:anywhere}.segments{display:flex;height:12px;border-radius:9px;overflow:hidden;margin:14px 0;background:#ccd3ce}
.segments i:first-child{background:var(--green)}.segments i+i{background:#e4a143}
@media(max-width:720px){main{margin:14px auto}header,section{padding:20px 16px}.grid{grid-template-columns:1fr 1fr}.grid b{font-size:21px}
.row{grid-template-columns:1fr 66px 64px;gap:3px}.row small{display:inline;margin-left:5px;font-size:11px}
.row .plot{grid-row:2;grid-column:1/3;height:20px}.bar{top:9px}.plot i{top:5px}.row span{grid-row:3;grid-column:1/4;text-align:left}
.row strong{grid-row:2;grid-column:3}.axis{display:none}td,th{padding:8px 6px;font-size:13px}.row b{grid-column:2/4;text-align:right}}
@media print{body{background:white}main{width:100%;margin:0}section{break-inside:avoid}*{print-color-adjust:exact}}
</style>`;

export function intervalChart(tests) {
const limit = Math.max(5, Math.ceil(Math.max(...tests.flatMap(([, , s]) => s.ci95.map(Math.abs)))/5)*5);
const coord = v => (v/limit+1)*50;
function whisker([table, label, s]) {
  const [lo, hi] = s.ci95;
  return `<div class="row ${lo>0?'up':hi<0?'down':''}">
    <div>${table}<small>${num(s.samples)} 墙</small></div><b>${label}</b>
    <div class="plot"><div class="bar" style="left:${coord(lo)}%;width:${coord(hi)-coord(lo)}%"></div>
      <i style="left:${coord(s.mean_delta)}%"></i></div>
    <strong>${signed(s.mean_delta)}</strong><span>[${signed(lo)}, ${signed(hi)}]</span></div>`;
}
return `<div id="forest"><div class="row axis"><div>其余三家</div><b>对比</b><div>−${limit}<span>0</span>+${limit}</div><span>分 / 副</span><span>95% 区间</span></div>
${tests.map(whisker).join('')}</div>`;
}

export function trainingChart(t,c) {
return `<section><div class="head"><h2>训练过程</h2><select id="metric" aria-label="选择曲线">
${['采样和更新合计速度 · 副/秒','学习位有效决策数','策略熵','近似 KL 散度','裁剪占比 · %','价值损失 · MSE'].map((n,i)=>`<option value="${i}">${n}</option>`).join('')}</select></div>
<canvas id="curve" aria-label="按轮次查看训练变化"></canvas>
<input type="range" id="slider" min="1" max="${t.rounds}" value="${t.rounds}" aria-label="轮次">
<output id="readout"></output><p class="hint">拖动滑块查看各轮。单轮速度只含采样和更新，页首总速度另含初始化、存盘等开销。训练曲线用于观察运行状态，棋力由独立评测判断。</p>
<div class="segments"><i style="width:${pct(t.rollout_s/t.elapsed_s)}"></i><i style="width:${pct(t.update_s/t.elapsed_s)}"></i></div>
<p>对局采样 ${f(t.rollout_s)} 秒（${pct(t.rollout_s/t.elapsed_s)}） · 参数更新 ${f(t.update_s)} 秒 · 其余 ${f(t.elapsed_s-t.rollout_s-t.update_s)} 秒</p>
<small>每次推理平均 ${f(t.mean_batch)} 条决策。学习位 ${f(t.learning_s)} 条 / 秒。每轮 ${c.per_round} 副，${c.tables} 桌，${c.workers} 个工作线程，${c.device.toUpperCase()} 更新 ${c.epochs} 遍，批量 ${c.batch}。</small></section>`;
}

export function controls(rounds) {
const training = rounds.map(r => [r.hands/(r.rollout_s+r.update_s),r.learning,r.entropy,
    r.approx_kl,100*r.clip_fraction,r.value_mse]);
return `<script>
const byId=id=>document.getElementById(id);
const group=byId('group'), metric=byId('metric'), canvas=byId('curve'), slider=byId('slider');
const data=${JSON.stringify(training)};
function showGroup() {
  for(const body of document.querySelectorAll('tbody[data-group]')) body.hidden=body.dataset.group!==group.value;
}
function draw(){
 const k=+metric.value, index=slider.value-1, vals=data.map(r=>r[k]);
 const w=canvas.clientWidth,h=canvas.clientHeight, d=window.devicePixelRatio||1;
 canvas.width=w*d;canvas.height=h*d;
 const ctx=canvas.getContext('2d');ctx.scale(d,d);
 const lo=Math.min(...vals), hi=Math.max(...vals), span=hi-lo||1;
 const tx=i=>58+(w-66)*i/Math.max(1,vals.length-1);
 const ty=v=>h-14-(h-28)*(v-lo)/span;
 const label=v=>v.toFixed([2,0,3,5,2,4][k]);
 ctx.font='12px system-ui';ctx.fillStyle='#52666d';ctx.strokeStyle='#e2eae7';
 for(let i=0;i<=4;i++){
  const v=lo+span*i/4,y=ty(v);ctx.fillText(label(v),0,y+4);
  ctx.beginPath();ctx.moveTo(55,y);ctx.lineTo(w-4,y);ctx.stroke();
 }
 ctx.beginPath();vals.forEach((v,i)=>ctx.lineTo(tx(i),ty(v)));ctx.strokeStyle='#09725b';ctx.lineWidth=1.8;ctx.stroke();
 ctx.fillStyle='#cf7333';ctx.fillRect(tx(index),5,1,h-10);ctx.beginPath();ctx.arc(tx(index),ty(vals[index]),4,0,2*Math.PI);ctx.fill();
 byId('readout').textContent='第 '+(index+1)+' / '+vals.length+' 轮　'+metric.selectedOptions[0].text+'　'+label(vals[index]);
}
canvas.onpointermove=e=>{slider.value=1+Math.round((e.offsetX-58)/(canvas.clientWidth-66)*(data.length-1));draw()};
group.onchange=showGroup;metric.onchange=slider.oninput=window.onresize=draw;showGroup();draw();
</script>`;
}
