"""M9 同一建模方法的消融。两癞和三癞以上分别拟合，同一局面为重抽单位。"""
import time

import numpy as np
import torch

from bridge import dump
from lai_data import dataset,opportunities,pair_delta
from lai_fit import features
from ppo import sha
from small_data import read,require
from value_data import archive,lai_count,paired,variability,weights
from value_walls import frozen,natural,parser,setup

SEED=942517
DRAWS=128
MARGINS=(0.,5.,10.,20.)
SCHEMA='value-ridge-1'


def design(obs,k,g,extra):
    x,scale,names=features(obs,k,g,extra)
    a=(extra[:,8]>0)|((extra[:,8]==0)&(k<g))
    return x.numpy().astype(float),scale.numpy().astype(float),names,lai_count(obs)>=3,a


def inputs(d,mask):
    ids=d['ids'][mask]
    result=design(d['obs'][mask],ids[:,3],ids[:,4],d['extra'][mask])
    np.testing.assert_array_equal(result[-1],ids[:,5])
    return result


def ridge(x,y,w):
    # 加权均值、方差与目标使用相同的样本权重。沿用 M8 选中的岭强度 1。
    p=w/w.sum()
    avg=p@x
    sd=np.maximum(.001,np.sqrt(p@((x-avg)**2)))
    z=np.clip((x-avg)/sd,-5,5)
    center=p@z
    z-=center
    bias=p@y
    beta=np.linalg.solve((z.T*p)@z+np.eye(z.shape[1]),z.T@(p*(y-bias)))
    return np.r_[avg,sd,beta,bias-center@beta]


def cluster_weights(w,stratum,rng):
    # 每面原墙只含一个起点。固定增采层和自然层的总权重，在层内按起点重抽。
    result=np.zeros_like(w)
    for flag in np.unique(stratum):
        ix=np.flatnonzero(stratum==flag)
        result[ix]=w[ix]*np.bincount(rng.integers(len(ix),size=len(ix)),minlength=len(ix))
    return result


def train(d,one=False,draws=0):
    x,scale,names,many,_=inputs(d,slice(None))
    target=paired(d)
    y=(target[:,0] if one else target.mean(1))/scale
    w=weights(d)
    rng=np.random.default_rng(SEED)
    heads=[]
    for flag in (False,True):
        ix=many==flag
        xx,yy,ww=x[ix],y[ix],w[ix]
        require(len(xx)>0,"缺少多癞分层")
        fits=[ridge(xx,yy,ww)]
        for _ in range(draws):
            ws=cluster_weights(ww,d['initial'][ix],rng)
            fits.append(ridge(xx,yy,ws))
        heads.append(torch.from_numpy(np.stack(fits)))
    return dict(names=names,heads=heads)


def predict(params,design_data):
    x,scale,names,many,a=design_data
    require(names==params['names'],"M9 输入版本不匹配")
    width=x.shape[1]
    out=np.empty((len(x),len(params['heads'][0])))
    for flag,head in enumerate(params['heads']):
        ix=many==flag
        if not ix.any():
            continue
        xx=x[ix]
        for j,r in enumerate(head.numpy()):
            norm=(xx-r[:width])/r[width:2*width]
            out[ix,j]=np.clip(norm,-5,5)@r[2*width:-1]+r[-1]
    out*=scale[:,None]
    require(np.isfinite(out).all(),"分差估计异常")
    delta=out[:,0]
    if out.shape[1]==1:
        return delta,None
    # A 若留，则改杠的优势为负分差。两个方向的保守程度相同。
    gain=out*np.where(a,-1.,1.)[:,None]
    lower=np.quantile(gain[:,1:],.10,axis=1)
    return delta,np.minimum(lower,gain[:,0])


def conservative(a,lower,margin):
    return np.where(lower>margin,~a,a)


class Gate:
    def __init__(self,params,margin):
        self.params=params
        self.margin=margin

    def __call__(self,obs,k,g,extra):
        info=design(obs[None],np.array([k]),np.array([g]),extra[None])
        _,lower=predict(self.params,info)
        return bool(conservative(info[-1],lower,self.margin)[0])


def load_model(root):
    lock=frozen(root)
    obj=torch.load(root/'gate.pt',weights_only=True,map_location='cpu')
    require(obj['schema']==SCHEMA and obj['design']==lock['design']
            and obj['margin']==lock['margin'] and obj['margin'] in MARGINS,"M9 模型变化")
    return obj,Gate(obj['models']['plus'],obj['margin'])


def tune(a,lower,y):
    scores=[]
    for m in MARGINS:
        keep=conservative(a,lower,m)
        gain=(keep.astype(float)-a)*y
        scores.append(dict(margin=m,changed=int((a!=keep).sum()),net=float(gain.sum()),
                           per_case=float(gain.mean())))
    # 固定候选集，优先开发集总净分，相同时选较高门槛。零次改打表示退回 A。
    return max(scores,key=lambda r:(r['net'],r['margin']))['margin'],scores


def run(root,parent,seven,eight):
    a,_=setup(root,parent,seven,eight)
    require(not (root/'freeze.json').exists(),"该实验已冻结，请勿改写")
    base,old=archive(root,'base',parent,seven,eight,a)
    extra,rare=archive(root,'rare',parent,seven,eight,a)
    dev,dev_stats=natural(root,'dev',a)
    prev,prev_stats=dataset(eight,'dev',parent,seven,a)
    all_data={k:np.concatenate([base[k],extra[k]]) for k in base}
    t=time.monotonic()
    models={'once':train(base,one=True),'multi':train(base),'plus':train(all_data,draws=DRAWS)}
    checks=[]
    # 开发集按整面墙互斥。M8 开发集只参与门槛选型，测试完全使用 M9 新墙。
    for d in (prev,dev):
        mask=opportunities(d)
        info=inputs(d,mask)
        _,lower=predict(models['plus'],info)
        checks.append((info[-1],lower,pair_delta(d)[mask]))
    margin,scores=tune(*(np.concatenate(v) for v in zip(*checks)))
    design_hash=sha(root/'design.json')
    path=root/'gate.pt'
    torch.save(dict(models=models,margin=margin,schema=SCHEMA,design=design_hash),path)
    lock=dict(gate=sha(path),design=design_hash,seed=SEED,draws=DRAWS,margin=margin,scores=scores,
              seconds=time.monotonic()-t,dev_cases=[len(v[0]) for v in checks],
              base=old,rare=rare,dev=dev_stats,previous_dev=prev_stats,
              weight=float(weights(all_data)[-1]),noise=variability(base),rare_noise=variability(extra))
    dump(root/'freeze.json',lock)
    saved,_=load_model(root)
    np.testing.assert_array_equal(predict(saved['models']['plus'],info)[1],lower)
    print({k:v for k,v in lock.items() if k not in ('base','rare','dev','previous_dev')})
    print('base and rare',old['eligible'],old['stratum'],rare['eligible'],'different',old['m8_different'])


if __name__=='__main__':
    a=parser().parse_args()
    run(a.root,a.parent,a.seven,a.eight)
