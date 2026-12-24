"""M9 同一起点等权。逐行核对第一对原墙和 M8 档案、动作和层内入样条件。"""
import numpy as np

from bridge import INPUT, STATE, MAX_ACTIONS, ACTION, native
from lai_collect import FIELDS
from ppo import sha
from small_data import read, require
from value_collect import PART, source
from value_walls import WALLS, REPEATS, frozen

COLUMNS=('ids','obs','extra','out','initial')


def lai_count(x):
    return (x[:,:34]*(x[:,102:136]>0)).sum(1)


def checks(d,roots,reps):
    n=len(roots)
    ids,x,e,y,initial=[d[k] for k in COLUMNS]
    require(ids.shape==(n,7) and x.shape==(n,INPUT) and e.shape==(n,9)
            and y.shape==(n,reps,2,len(FIELDS)) and initial.shape==(n,),"续打形状错误")
    np.testing.assert_array_equal(ids[:,:2],roots)
    require(len(np.unique(ids[:,0]))==n and np.isfinite(e).all(),"根局面重复或特征异常")
    mask=ids[:,2]>=0
    require((ids[~mask,2:]==-1).all() and not x[~mask].any() and not e[~mask].any()
            and (y[~mask]==y[~mask,:1,:1]).all(),"无机会分支不一致")
    require((ids[mask,2]<1024).all() and (ids[mask,6]==0).all()
            and np.isin(ids[mask,5],[0,1]).all() and (ids[mask,3:5]>=0).all()
            and (ids[mask,3:5]<MAX_ACTIONS).all(),"分支元数据异常")
    act=x[mask,STATE:].reshape(-1,MAX_ACTIONS,ACTION)
    index=np.arange(len(act))
    k,g=ids[mask,3],ids[mask,4]
    require((lai_count(x[mask])>=2).all() and not act[:,:,8].any()
            and (act[index,k,0]==4).all() and (act[index,g,2]==4).all()
            and (act[index,g,17]==4).all() and (act[index,g,44]==e[mask,5]).all()
            and (x[mask,712]==e[mask,0]//4).all(),"留癞机会或和张错误")
    require((y[...,-1]==-1).all() and np.isin(y[...,1:6],[0,1]).all()
            and (y[...,2:5]<=y[...,1:2]).all() and (y[...,1]+y[...,5]<=1).all(),"续打结果异常")
    return mask


def archive(root,key,parent,seven,eight,a):
    require(key in ('base','rare','rare_test'),"未知分层")
    if key=='rare_test':
        frozen(root)
    folder=root/key
    stats=read(folder/'done.json')
    reps=1 if key=='rare_test' else REPEATS
    if key=='base':
        original,hits=source(eight,parent,seven,a,4)
        roots=original['ids'][:,:2].tolist()
    else:
        roots=native.rare_roots(*WALLS[key],4)
        hits=set(roots)
    require(stats['roots']==len(roots) and stats['reps']==reps,"起点或重复计数变化")
    blocks=[]
    for i in range(0,len(roots),PART):
        path=folder/f'{i:05d}.npz'
        require(stats['hashes'][path.name]==sha(path),"续打分片变化")
        with np.load(path,allow_pickle=False) as z:
            blocks.append({k:z[k] for k in COLUMNS})
    d={k:np.concatenate([b[k] for b in blocks]) for k in COLUMNS}
    case=checks(d,roots,reps)
    np.testing.assert_array_equal(d['initial'],[tuple(row) in hits for row in roots])
    rare=d['initial'] & (lai_count(d['obs'])>=3) & case
    if key=='base':
        for k in ('ids','obs'):
            np.testing.assert_array_equal(d[k],original[k])
        np.testing.assert_allclose(d['extra'],original['extra'],rtol=1e-5,atol=1e-4)
        # 仅审计，绝不能按两条路径的输赢取舍样本。
        stats['m8_different']=int((d['out'][:,0]!=original['out'][:,:,0]).any((1,2)).sum())
        require(case.all(),"M8 的起点未全部还原")
        keep=case
    else:
        keep=rare
    return {k:v[keep] for k,v in d.items()},dict(stats,eligible=int(keep.sum()),stratum=int(rare.sum()))


def paired(d):
    return (d['out'][:,:,1,0]-d['out'][:,:,0,0])/6.


def weights(d):
    # 只扩充“起手与触发时均至少三癞”层。恢复该层在 M8 原训练集中的权重和。
    target=d['initial'] & (lai_count(d['obs'])>=3)
    old=d['ids'][:,0]<WALLS['rare'][0]
    require(old.any() and (old&target).any() and (target|old).all(),"增采层错误")
    w=np.ones(len(old))
    w[target]=(old&target).sum()/target.sum()
    np.testing.assert_allclose([w.sum(),w[target].sum()],[old.sum(),(old&target).sum()])
    return w


def variability(d):
    y=paired(d)
    a=y[:,0]
    mean=y.mean(1)
    return dict(roots=len(y),changed=int((np.ptp(y,axis=1)>0).sum()),
                single_mean=float(a.mean()),single_sd=float(a.std(ddof=1)),
                average_mean=float(mean.mean()),average_sd=float(mean.std(ddof=1)),
                within_sd=float(np.sqrt(y.var(1,ddof=1).mean())),
                flip=int(((y.min(1)<0)&(y.max(1)>0)).sum()))
