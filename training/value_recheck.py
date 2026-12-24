"""仅复查冻结 M9 在 A 原路径上实际改动的局面，排除原墙，重排 120 次。"""
import time
import numpy as np

from bridge import dump
from lai_collect import BatchPolicy
from lai_data import dataset,opportunities
from small_data import require,read
from value_collect import continuations
from value_data import archive,lai_count,paired
from value_eval import as_cases
from value_fit import inputs,load_model,predict
from value_walls import frozen,natural,parser,save,setup

SEEDS=range(108000001,108000009)
N=16


def chosen(d,obj):
    mask=opportunities(d)
    info=inputs(d,mask)
    delta,lower=predict(obj['models']['plus'],info)
    change=lower>obj['margin']
    rows={k:d[k][mask][change] for k in ('ids','obs','extra','out')}
    rows['out']=rows['out'][:,:,0]
    rows['point']=np.where(info[-1],-delta,delta)[change]
    rows['bound']=lower[change]
    return rows


def replay(a,d,workers):
    blocks=[]
    roots=[tuple(row) for row in d['ids'][:,:2].tolist()]
    for seed in SEEDS:
        parts=[]
        for i in range(0,len(roots),24):
            rows=continuations(BatchPolicy(a),roots[i:i+24],workers,N,seed)
            ix=slice(i,i+24)
            for k in ('ids','obs'):
                np.testing.assert_array_equal(rows[k],d[k][ix])
            np.testing.assert_allclose(rows['extra'],d['extra'][ix],rtol=1e-5,atol=1e-4)
            np.testing.assert_array_equal(rows['out'][:,0],d['out'][ix])
            parts.append(paired(rows)[:,1:])
        blocks.append(np.concatenate(parts))
    return np.concatenate(blocks,axis=1)


def run(root,parent,seven,eight,workers):
    t=time.monotonic()
    a,_=setup(root,parent,seven,eight)
    obj,_=load_model(root)
    lock=frozen(root)
    summary=read(root/'summary.json')
    require(summary['gate']==lock['gate'],"正式评估与权重不匹配")
    prev,_=dataset(eight,'dev',parent,seven,a)
    dev,_=natural(root,'dev',a)
    official,_=natural(root,'test',a)
    rare,_=archive(root,'rare_test',parent,seven,eight,a)
    groups=[chosen(d,obj) for d in (prev,dev,official,as_cases(rare))]
    split=[k for k,g in zip(('dev','dev','natural','special'),groups) for _ in g['ids']]
    tune=next(row for row in lock['scores'] if row['margin']==lock['margin'])
    require(split.count('dev')==tune['changed'] and all(
        split.count(k)==summary[k]['counts']['gain_changed'] for k in ('natural','special')),
        "未覆盖全部改打")
    cases=[]
    if split:
        d={key:np.concatenate([g[key] for g in groups]) for key in groups[0]}
        direction=1.-2*d['ids'][:,5]
        single=paired(dict(out=d['out'][:,None]))[:,0]*direction
        gain=replay(a,d,workers)*direction[:,None]
        save(root/'recheck.npz',ids=d['ids'],single=single,gain=gain)
        held=lai_count(d['obs'])
        for i,(key,ids) in enumerate(zip(split,d['ids'])):
            cases.append(dict(split=key,wall=int(ids[0]),seat=int(ids[1]),lai=int(held[i]),
                move='gang' if ids[5] else 'keep',point=float(d['point'][i]),bound=float(d['bound'][i]),
                original=float(single[i]),average=float(gain[i].mean()),
                se=float(gain[i].std(ddof=1)/np.sqrt(gain.shape[1]))))
    data=dict(gate=lock['gate'],seeds=list(SEEDS),count=len(SEEDS)*(N-1),cases=cases,
              seconds=time.monotonic()-t)
    dump(root/'recheck.json',data)
    for key in ('dev','natural','special'):
        rows=[row for row in cases if row['split']==key]
        if rows:
            print(key,len(rows),{k:round(float(np.mean([r[k] for r in rows])),3)
                                for k in ('point','original','average')})


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=7)
    args=p.parse_args()
    run(args.root,args.parent,args.seven,args.eight,args.workers)
