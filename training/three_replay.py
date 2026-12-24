"""自然场额外续打。保留原墙排名，另检验中途补成三癞时预测能否迁移。"""
import time
import numpy as np

from bridge import dump
from lai_collect import BatchPolicy
from ppo import sha
from small_data import read,require
from small_eval import intervals,REPS
from three_collect import repeated
from three_data import check,delta
from three_fit import actions,decide,estimate,load_three
from three_walls import BATCH,frozen,natural,opening,parser,save,setup
from value_data import lai_count
from value_fit import inputs


def summarize(d,obj,reps=REPS):
    ids=d['ids']
    shape=ids.shape[:2]
    case=ids[:,:,2]>=0
    held=lai_count(d['obs'].reshape(-1,d['obs'].shape[-1])).reshape(shape)
    require((held[case]>=3).all(),"重放范围包含两癞")
    initial=d['initial']
    a=ids[:,:,5]==1
    pred=np.zeros(shape)
    at3=held==3
    if at3.any():
        pred[at3]=estimate(obj['model'],inputs(d,at3))
    play=actions(a,held,initial,pred,obj['margin'])
    changed=play!=a
    y=d['mean']
    raw=decide(a,pred,0)
    extrapolate=decide(a,pred,obj['margin'])
    gain=(play.astype(float)-a)*y
    metrics={}
    def add(key,v,mask):
        metrics[key]=((v*mask).sum(1),mask.sum(1))
    add('m10_m7',gain,np.ones(shape,bool))
    add('per_change',gain,changed)
    counts={}
    for key,m in dict(start3=at3&(initial==3),later3=at3&(initial<3),
                      from4=at3&(initial==4),start4=(held==4)&(initial==4),
                      later4=(held==4)&(initial<4)).items():
        counts[key]=dict(n=int(m.sum()),swaps=int((m&changed).sum()),base_hold=int((m&a).sum()))
        add(key+'_m10',gain,m)
        add(key+'_gang_keep',-y,m)
        add(key+'_gang_m7',-y*a,m)
        if key in ('start3','later3','from4'):
            counts[key].update(raw_swaps=int((m&(raw!=a)).sum()),
                               threshold_swaps=int((m&(extrapolate!=a)).sum()))
            add(key+'_raw',(raw.astype(float)-a)*y,m)
            add(key+'_threshold',(extrapolate.astype(float)-a)*y,m)
    return dict(counts=counts,changed=int(changed.sum()),ci=intervals(metrics,reps))


def run(args):
    t=time.monotonic()
    a,seven=setup(args)
    root=args.root
    obj,_=load_three(root)
    lock=frozen(root)
    summary=read(root/'natural-summary.json')
    src,stats=natural(root,a)
    require(summary['gate']==lock['gate'] and summary['stats']==stats,"自然墙来源变化")
    ids=src['ids']
    held=lai_count(src['obs'].reshape(-1,src['obs'].shape[-1])).reshape(ids.shape[:2])
    d=dict(ids=ids.copy(),obs=src['obs'],extra=src['extra'],initial=opening(ids),
           mean=np.zeros(ids.shape[:2]))
    d['ids'][held<3,2:]=-1
    hashes={}
    for amount,repeats in [(3,16),(4,32)]:
        use=held==amount
        if not use.any():
            continue
        roots=[tuple(row) for row in ids[use][:,:2].tolist()]
        path=root/f'natural-{amount}-futures.npz'
        if not path.exists():
            parts=[repeated(BatchPolicy(a),seven,roots[i:i+BATCH],args.workers,repeats)
                   for i in range(0,len(roots),BATCH)]
            save(path,**{k:np.concatenate([p[k] for p in parts]) for k in parts[0]},gate=lock['gate'])
        with np.load(path) as z:
            require(str(z['gate'])==lock['gate'],"自然场重放规格变化")
            seq={k:z[k] for k in ('ids','obs','extra','out')}
        for k in ('ids','obs'):
            np.testing.assert_array_equal(src[k][use],seq[k])
        np.testing.assert_allclose(src['extra'][use],seq['extra'],rtol=1e-5,atol=1e-4)
        np.testing.assert_array_equal(src['out'][use],seq['out'][:,0])
        for s in range(4):
            mask=seq['ids'][:,1]==s
            if mask.any():
                check({k:v[mask] for k,v in seq.items()},[r for r in roots if r[1]==s],repeats,a)
        d['mean'][use]=delta(seq).mean(1)
        hashes[path.name]=sha(path)
        print('replayed',amount,len(roots),repeats,flush=True)
    report=summarize(d,obj)
    require(report['changed']==summary['report']['counts']['gain_changed'],"自然场改打数不同")
    dump(root/'replay.json',dict(**report,gate=lock['gate'],hashes=hashes,seconds=time.monotonic()-t))
    print(report['counts'],report['ci']['m10_m7'])


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=7)
    run(p.parse_args())
