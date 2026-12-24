"""M9 新墙八次续打诊断。只加载冻结模型，按起点汇总，独立于正式实战排名。"""
import time
import numpy as np

from bridge import dump,native
from lai_collect import BatchPolicy
from lai_fit import load_lai,samples
from ppo import sha
from small_data import read,require
from small_eval import intervals,REPS
from value_collect import BATCH,PART,continuations
from value_data import checks,lai_count,paired,variability
from value_fit import conservative,inputs,load_model,predict
from value_walls import WALLS,frozen,parser,save,setup

AUDIT=dict(normal=(105000001,4096),many=(107000001,196608))
FUTURES=8


def diagnose(data,obj,old,reps=REPS):
    info=inputs(data,slice(None))
    a=info[-1]
    forecasts={'m8':old.predict(*samples(data,slice(None)))}
    for key in ('once','multi','plus'):
        forecasts[key],lower=predict(obj['models'][key],info)
    actions={k:p>0 for k,p in forecasts.items()}
    actions['m9']=conservative(a,lower,obj['margin'])
    target=paired(data).mean(1)
    err={k:(p-target)**2 for k,p in forecasts.items()}
    gains={k:(v.astype(float)-a)*target for k,v in actions.items()}
    metrics={'gain_'+k:(v,np.ones(len(v))) for k,v in gains.items()}
    for l,r in [('multi','once'),('plus','multi'),('plus','m8')]:
        metrics['mse_'+l+'_'+r]=(err[l]-err[r],np.ones(len(target)))
    metrics['m9_plus']=(gains['m9']-gains['plus'],np.ones(len(target)))
    return dict(variability=variability(data),ci=intervals(metrics,reps),
                rmse={k:float(np.sqrt(v.mean())) for k,v in err.items()},
                changed={k:int((v!=a).sum()) for k,v in actions.items()})


def run(root,parent,seven,eight,workers):
    t=time.monotonic()
    a,_=setup(root,parent,seven,eight)
    obj,_=load_model(root)
    old=load_lai(eight,parent,seven)
    gate=frozen(root)['gate']
    folder=root/'diagnostic'
    folder.mkdir(exist_ok=True)
    design=dict(gate=gate,repeats=FUTURES,ranges={k:list(v) for k,v in AUDIT.items()})
    path=folder/'design.json'
    if path.exists():
        require(read(path)==design,"续打诊断规格变化")
    else:
        dump(path,design)
    result=dict(**design,workers=workers)
    ranges=sorted([*WALLS.values(),*AUDIT.values()])
    require(all(a+n<=b for (a,n),(b,_) in zip(ranges,ranges[1:])),"诊断牌墙范围冲突")
    for k,(start,count) in AUDIT.items():
        selected=(native.rare_roots(start,count,workers) if k=='many'
                  else [(i,(i-1)//4%4) for i in range(start,start+count)])
        blocks=[]
        hashes={}
        seconds=0.
        for j in range(0,len(selected),PART):
            subset=selected[j:j+PART]
            path=folder/f'{k}-{j:05d}.npz'
            if not path.exists():
                t0=time.monotonic()
                parts=[continuations(BatchPolicy(a),subset[i:i+BATCH],workers,FUTURES)
                       for i in range(0,len(subset),BATCH)]
                save(path,**{key:np.concatenate([p[key] for p in parts]) for key in parts[0]},
                     seconds=time.monotonic()-t0)
            hashes[path.name]=sha(path)
            with np.load(path) as z:
                d={key:z[key] for key in ('obs','extra','out','ids')}
                seconds+=float(z['seconds'])
            d['initial']=np.full(len(subset),k=='many')
            use=checks(d,subset,FUTURES)
            if k=='many':
                use &= lai_count(d['obs'])>=3
            blocks.append({key:v[use] for key,v in d.items() if key!='initial'})
            print(k,j+len(subset),len(selected),round(seconds,1),flush=True)
        rows={key:np.concatenate([b[key] for b in blocks]) for key in blocks[0]}
        diag=diagnose(rows,obj,old)
        result[k]=dict(**diag,hashes=hashes,seconds=seconds,selected=len(selected))
        print(k,len(rows['ids']),diag['rmse'])
    dump(root/'diagnostic.json',dict(**result,elapsed=time.monotonic()-t))


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=8)
    args=p.parse_args()
    run(args.root,args.parent,args.seven,args.eight,args.workers)
