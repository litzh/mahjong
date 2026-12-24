"""单独检验四癞的事后假设。使用全新的独立牌墙，模型与门槛均已冻结。"""
import time
import numpy as np

from bridge import dump,native
from lai_collect import BatchPolicy
from lai_fit import load_lai,samples
from ppo import sha
from small_data import require
from small_eval import intervals,REPS
from value_collect import continuations
from value_data import checks,lai_count,paired
from value_fit import conservative,inputs,load_model,predict
from value_walls import frozen,parser,setup,save

START=110000001
BLOCK=524288
BLOCKS=8
BATCH=24
REPEATS=16


def compare(y,a,old,proposed,hold,reps=REPS):
    all_cases=np.ones_like(a)
    metrics={}
    actions=dict(m8=old,plus=proposed,m9=hold,gang=~all_cases,keep=all_cases)
    for k,v in actions.items():
        metrics[k+'_a']=((v.astype(float)-a)*y,all_cases)
    metrics['m9_m8']=((hold.astype(float)-old)*y,all_cases)
    metrics['m9_gang']=(hold*y,all_cases)
    metrics['gang_keep']=(-y,all_cases)
    # 检查 A 原本留癞时，这个模型选中和放弃的两组杠癞机会。
    for key,mask in [('taken',a&~hold),('missed',a&hold),('other',~a&hold)]:
        metrics[key]=((y if key=='other' else -y)*mask,mask)
    return intervals(metrics,reps)


def run(root,parent,seven,eight,workers):
    t=time.monotonic()
    a,_=setup(root,parent,seven,eight)
    obj,_=load_model(root)
    old=load_lai(eight,parent,seven)
    roots=[]
    for i in range(BLOCKS):
        roots.extend(native.rare_roots(START+i*BLOCK,BLOCK,workers,4))
    screened=time.monotonic()-t
    require(len(roots)>0 and roots==sorted(set(roots)),"四癞筛选异常")
    parts=[]
    for j in range(0,len(roots),BATCH):
        parts.append(continuations(BatchPolicy(a),roots[j:j+BATCH],workers,REPEATS))
        print('four',min(j+BATCH,len(roots)),len(roots),round(time.monotonic()-t,2),flush=True)
    data={k:np.concatenate([p[k] for p in parts]) for k in parts[0]}
    data['initial']=np.ones(len(roots),bool)
    path=root/'four.npz'
    save(path,**data)
    mask=checks(data,roots,REPEATS)&(lai_count(data['obs'])==4)
    info=inputs(data,mask)
    base=info[-1]
    pred,lower=predict(obj['models']['plus'],info)
    hold=conservative(base,lower,obj['margin'])
    eight_hold=old.predict(*samples(data,mask))>0
    y=paired(data)[mask]
    decisions=(base,eight_hold,pred>0,hold)
    stats=dict(gate=frozen(root)['gate'],hash=sha(path),start=START,walls=BLOCK*BLOCKS,
               roots=len(roots),eligible=len(y),screening=screened,workers=workers,
               repeats=REPEATS,counts={k:int(v.sum()) for k,v in
               zip(('a','m8','plus','m9'),decisions)},to_gang=int((base&~hold).sum()),
               to_keep=int((~base&hold).sum()),original=compare(y[:,0],*decisions),
               averaged=compare(y.mean(1),*decisions),seconds=time.monotonic()-t)
    dump(root/'four.json',stats)
    print('four',len(y),stats['counts'],stats['to_gang'],stats['to_keep'])
    for key in ('original','averaged'):
        print(key,{k:round(v['mean'],2) for k,v in stats[key].items() if v})


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=10)
    args=p.parse_args()
    run(args.root,args.parent,args.seven,args.eight,args.workers)
