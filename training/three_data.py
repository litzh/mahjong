"""M10 牌墙及分支校验。所有统计、选型均按真实起点等权。"""
import numpy as np

from lai_collect import FIELDS
from lai_data import validate
from ppo import sha
from small_data import read,require
from three_collect import roots_for
from three_walls import GROUPS,PART,frozen
from value_data import lai_count

COLUMNS=('ids','obs','extra','out')


def check(d,roots,reps,a):
    n=len(roots)
    ids,y=d['ids'],d['out']
    require(len(set(w for w,_ in roots))==n and y.shape==(n,reps,2,2,len(FIELDS)),
            "重复起点或续打次数异常")
    original={k:d[k][:,None] for k in COLUMNS[:-1]}
    original.update(out=y[:,:1],l2=np.empty(0))
    validate(original,0,n,False,a,root_pairs=roots)
    case=ids[:,2]>=0
    prior=ids[:,6]==1
    require((y[~case]==y[~case,:1,:1]).all(),"未干预却出现分支差异")
    off,on=y[:,:,:,0],y[:,:,:,1]
    rev=on[:,:,:,-1]
    require((off[:,:,:,-1]==-1).all() and (off[rev<0]==on[rev<0]).all(),
            "未过和却发生 M7 差异")
    require((off[prior]==off[prior,:1,:1]).all() and (rev[prior]==rev[prior,:1,:1]).all(),
            "分叉前过和记录未继承")
    after=case&~prior
    require(((rev[after]<0)|(rev[after]>ids[after,2,None,None])).all(),"分叉后过和版本错误")
    require(np.isin(y[...,1:6],[0,1]).all() and (y[...,2:5]<=y[...,1:2]).all()
            and (y[...,1]+y[...,5]<=1).all(),"非法结算标记")
    return case


def archive(root,key,a):
    require(key in GROUPS,"未知的 M10 起点集合")
    if key in ('three','four'):
        frozen(root)
    folder=root/key
    stats=read(folder/'done.json')
    _,_,amount,reps=GROUPS[key]
    roots=roots_for(key,4)
    design=sha(root/'design.json')
    require(stats['design']==design and stats['roots']==len(roots) and stats['reps']==reps,
            "起点或方案变化")
    parts=[]
    elapsed=0.
    for i in range(0,len(roots),PART):
        path=folder/f'{i:05d}.npz'
        require(stats['hashes'][path.name]==sha(path),"M10 续打分片变化")
        with np.load(path) as z:
            require(str(z['design'])==design,"旧版分片")
            parts.append({k:z[k] for k in COLUMNS})
            elapsed+=float(z['seconds'])
    require(abs(elapsed-stats['seconds'])<1e-5,"续打时间记录变化")
    d={k:np.concatenate([p[k] for p in parts]) for k in COLUMNS}
    case=check(d,roots,reps,a)
    use=case & (lai_count(d['obs'])==amount)
    require(use.any(),"无匹配的多癞起点")
    stats.update(eligible=int(use.sum()),opportunities=int(case.sum()),held=amount,
                 prior=int((d['ids'][use,6]==1).sum()))
    return {k:v[use] for k,v in d.items()},stats


def delta(d,seven=True):
    out=d['out'][:,:,:,int(seven),0]
    return (out[:,:,1]-out[:,:,0])/6.


def variability(d):
    y=delta(d)
    return dict(n=len(y),flip=int(((y.min(1)<0)&(y.max(1)>0)).sum()),
                sd={str(r):float(y[:,:r].mean(1).std(ddof=1)) for r in (1,4,16,32) if r<=y.shape[1]},
                m7=int((d['out'][:,:,:,1,-1]>=0).any((1,2)).sum()))
