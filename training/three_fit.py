"""M10 三癞专用估值。三组开发墙以独立起点判断是否值得改变 A + M7。"""
import time
import numpy as np
import torch

from bridge import dump
from ppo import sha
from small_data import require
from small_eval import REPS
from three_data import archive,delta,variability
from three_walls import DEV,MARGINS,MIN_FOLD,MIN_TOTAL,SCHEMA,frozen,parser,setup
from value_data import lai_count
from value_fit import design,inputs,ridge

RESAMPLE_SEED=2026122410
LABELS=(1,4,16)


def fit(d):
    info=inputs(d,slice(None))
    x,scale,names,_,_=info
    y=delta(d)
    require((lai_count(d['obs'])==3).all() and y.shape==(len(x),16),"非三癞训练标签")
    heads={}
    for r in LABELS:
        beta=ridge(x,y[:,:r].mean(1)/scale,np.ones(len(x)))
        heads[str(r)]=torch.from_numpy(beta)
    return dict(names=names,heads=heads)


def estimate(model,info,r=16):
    x,scale,names,_,_=info
    require(model['names']==names,"三癞特征不一致")
    p=model['heads'][str(r)].numpy()
    n=x.shape[1]
    z=np.clip((x-p[:n])/p[n:2*n],-5,5)
    result=(z@p[2*n:-1]+p[-1])*scale
    require(np.isfinite(result).all(),"非有限分差")
    return result


def decide(a,advantage,margin):
    if margin is None:
        return a.copy()
    gain=np.where(a,-advantage,advantage)
    return np.where(gain>margin,~a,a)


def actions(a,held,initial,advantage,margin):
    # 本次机会只消费一次。起手不足而后来摸成的局面不外推。
    three=(held==3)&(initial==3)
    four=(held==4)&(initial==4)
    chose=np.where(three,decide(a,advantage,margin),a)
    return np.where(four,False,chose)


def tune(folds,reps=REPS):
    require(len(folds)==len(DEV),"需要三批验证墙")
    rng=np.random.default_rng(RESAMPLE_SEED)
    samples=np.zeros((reps,len(MARGINS)))
    reports=[dict(margin=m,folds=[]) for m in MARGINS]
    n=0
    for key,(a,advantage,y) in zip(DEV,folds):
        require(len(y)>1 and a.shape==y.shape==advantage.shape,"开发集形状错误")
        n+=len(y)
        gains=[]
        for c in reports:
            hold=decide(a,advantage,c['margin'])
            net=(hold.astype(float)-a)*y
            gains.append(net)
            # 移除该批最大正贡献后还剩多少，不足零的贡献不移除。
            trimmed=float(net.sum()-max(net.max(),0.))
            c['folds'].append(dict(key=key,n=len(y),changed=int((a!=hold).sum()),
                                   gain=float(net.mean()),sum=float(net.sum()),trimmed=trimmed))
        matrix=np.column_stack(gains)
        # 相同起点的多次未来已取均值。每批独立抽墙，所有候选用同一组抽样索引。
        for i in range(0,reps,256):
            b=min(reps-i,256)
            ix=rng.integers(len(y),size=(b,len(y)))
            samples[i:i+b]+=matrix[ix].sum(1)
    low=np.quantile(samples/n,.05/len(MARGINS),axis=0)
    for c,bound in zip(reports,low):
        rows=c['folds']
        changed=sum(row['changed'] for row in rows)
        stable=sum(row['trimmed']>0 for row in rows)
        enough=changed>=MIN_TOTAL and min(row['changed'] for row in rows)>=MIN_FOLD
        accept=bool(enough and stable>=2 and bound>0)
        c.update(changed=changed,stable=stable,enough=enough,accept=accept,
                 lower=float(bound),gain=sum(row['sum'] for row in rows)/n)
    # 不改变 A + M7 的保底值为零。相同下限选择较高门槛。
    valid=[c for c in reports if c['accept']]
    pick=max(valid,key=lambda c:(c['lower'],c['margin']))['margin'] if valid else None
    return pick,reports


class Gate:
    def __init__(self,obj):
        self.model=obj['model']
        self.margin=obj['margin']

    def __call__(self,obs,keep,gang,extra,initial):
        info=design(obs[None],np.array([keep]),np.array([gang]),extra[None])
        a=info[-1]
        held=lai_count(obs[None])
        if held[0]!=initial or initial not in (3,4):
            return bool(a[0])
        if initial==4:
            return False
        return bool(decide(a,estimate(self.model,info),self.margin)[0])


def load_three(root):
    lock=frozen(root)
    obj=torch.load(root/'gate.pt',map_location='cpu',weights_only=True)
    require(obj['schema']==SCHEMA and obj['design']==lock['design']
            and obj['margin']==lock['margin'] and obj['margin'] in (None,*MARGINS),
            "M10 冻结参数不匹配")
    return obj,Gate(obj)


def run(args):
    a,_=setup(args)
    root=args.root
    require(not (root/'freeze.json').exists(),"本轮已冻结，请用新目录复跑")
    train,stats=archive(root,'train',a)
    dev=[archive(root,key,a) for key in DEV]
    t=time.monotonic()
    model=fit(train)
    folds=[]
    for d,_ in dev:
        info=inputs(d,slice(None))
        folds.append((info[-1],estimate(model,info),delta(d).mean(1)))
    margin,reports=tune(folds)
    design_hash=sha(root/'design.json')
    obj=dict(schema=SCHEMA,design=design_hash,model=model,margin=margin)
    torch.save(obj,root/'gate.pt')
    lock=dict(gate=sha(root/'gate.pt'),design=design_hash,margin=margin,scores=reports,
              train=stats,dev={key:st for key,(_,st) in zip(DEV,dev)},noise=variability(train),
              seconds=time.monotonic()-t,resamples=REPS,seed=RESAMPLE_SEED)
    dump(root/'freeze.json',lock)
    saved,_=load_three(root)
    np.testing.assert_array_equal(estimate(saved['model'],info),folds[-1][1])
    print('frozen',margin,lock['noise'],lock['seconds'])
    for row in reports:
        print({k:v for k,v in row.items() if k!='folds'})


if __name__=='__main__':
    run(parser().parse_args())
