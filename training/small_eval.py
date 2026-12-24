"""冻结后在独立新墙比较 M7、A、L2。所有比较按墙整组重抽。"""
import argparse
from pathlib import Path
import time

import numpy as np
import torch

from bridge import dump
from model import load
from small_collect import play, SPLITS, WIDTH
from small_data import dataset, read, require
from small_fit import load_gate, samples, summarize

REPS = 20000


def intervals(metrics, reps=REPS):
    """每项为分子、分母的逐墙总计，整面墙四座同时重抽，条件均值随每次重抽重算。"""
    names = list(metrics)
    values = np.column_stack([v for name in names for v in metrics[name]]).astype(np.float64)
    n = len(values)
    def ratio(s):
        a, b = s[...,::2], s[...,1::2]
        return np.divide(a,b,out=np.full_like(a,np.nan),where=b>0)
    rng = np.random.default_rng(2026122408)
    means = ratio(values.sum(0))
    samples = []
    for start in range(0,reps,64):
        m = min(64,reps-start)
        ix = rng.integers(n,size=(m,n),dtype=np.int32)
        ix += np.arange(m,dtype=np.int32)[:,None]*n
        counts = np.bincount(ix.ravel(),minlength=n*m).reshape(m,n)
        samples.append(ratio(counts @ values))
    samples = np.concatenate(samples)
    results = {}
    for i,name in enumerate(names):
        if not np.isfinite(means[i]):
            results[name] = None
            continue
        valid = samples[:,i][np.isfinite(samples[:,i])]
        results[name] = dict(mean=float(means[i]),ci95=np.quantile(valid,[.025,.975]).tolist(),
                             resamples=len(valid))
    return results


def predict(data, gate):
    mask = data['ids'][:,:,3] >= 0
    x,y = samples(data)
    pred = gate.predict(x)
    estimates = np.zeros(mask.shape)
    estimates[mask] = pred.numpy()
    cut = gate.params['ratio_cut']
    rule = np.zeros_like(mask)
    rule[mask] = (x[:,0]/x[:,16] <= cut).numpy()
    return estimates, rule, summarize(pred,y)


def select(data, take):
    if (take & (data['ids'][:,:,3] < 0)).any():
        raise ValueError("无过和机会却选择干预")
    return np.where(take[:,:,None],data['other'],data['base'])


def verify_live(data, gate, parent, take, workers):
    """同一测试前缀复跑，直接在决策点选牌，绝不读取候选分支的结算。"""
    model,_ = load(parent)
    start = SPLITS['test'][0]
    selected = select(data,take)
    for policy, expected in ((gate,selected),(lambda facts:False,data['base'])):
        for s in range(4):
            actual = play(model,start,np.full(WIDTH,s),workers,policy=policy)
            np.testing.assert_array_equal(actual[:,:5],data['ids'][:WIDTH,s])
            np.testing.assert_array_equal(actual[:,5:-6],data['x'][:WIDTH,s])
            np.testing.assert_array_equal(actual[:,-3:],expected[:WIDTH,s])
    return dict(hands_each=WIDTH*4, changed=int(take[:WIDTH].sum()), passed=True)


def summary(data, estimates, rule, reps=REPS):
    a, l2, other = data['base'], data['l2'], data['other']
    eligible = data['ids'][:,:,3] >= 0
    take = eligible & (estimates > 0)
    draw = data['x'][:,:,2] == 1
    chosen = select(data,take)
    baseline = select(data,rule)
    all_seats = np.ones_like(take)
    delta = (other[:,:,0]-a[:,:,0])/6.
    metrics = {}
    def add(name, values, mask=all_seats):
        metrics[name] = ((values*mask).sum(1),mask.sum(1))
    totals = {}
    for name,v in dict(a=a, l2=l2, m7=chosen, always=other, ratio=baseline).items():
        totals[name] = dict(net=float(v[:,:,0].mean()/6),hu=float(v[:,:,1].mean()),
                            gold=float(v[:,:,2].mean()))
        add(name+'_a',(v[:,:,0]-a[:,:,0])/6.)
    add('m7_l2',(chosen[:,:,0]-l2[:,:,0])/6.)
    add('a_l2',(a[:,:,0]-l2[:,:,0])/6.)
    add('m7_ratio',(chosen[:,:,0]-baseline[:,:,0])/6.)
    add('m7_always',(chosen[:,:,0]-other[:,:,0])/6.)
    add('hu_pp',(chosen[:,:,1]-a[:,:,1])*100.)
    add('gold_pp',(chosen[:,:,2]-a[:,:,2])*100.)
    groups = {}
    def group(key,mask):
        add(key,delta,mask)
        r = dict(count=int(mask.sum()),walls=int(mask.any(1).sum()))
        if mask.any():
            facts = data['x'][mask]
            r.update(estimate=float(estimates[mask].mean()), gain=float(delta[mask].mean()),
                     a_hu=float(a[mask,1].mean()),hu=float(other[mask,1].mean()),
                     gold=float(other[mask,2].mean()), now=float(facts[:,0].mean()),
                     self_live=float(facts[:,17].mean()), wall=float(facts[:,1].mean()),
                     fan=float(facts[:,4].mean()), sum_fan=float(facts[:,14].mean()),
                     ratio=float((facts[:,0]/facts[:,16]).mean()),
                     positive=int((delta[mask]>0).sum()), zero=int((delta[mask]==0).sum()),
                     negative=int((delta[mask]<0).sum()))
        groups[key] = r
    for key,mask in dict(eligible=eligible, take=take, keep=eligible&~take, rule=rule,
                         draw=eligible&draw,claim=eligible&~draw,
                         draw_take=take&draw,claim_take=take&~draw,
                         draw_keep=eligible&~take&draw,claim_keep=eligible&~take&~draw).items():
        group(key,mask)
    for key,lo,hi in [('loss',-np.inf,-100),('low',-100,-50),('near',-50,0),
                      ('edge',0,25),('high',25,np.inf)]:
        group(key,eligible&(estimates>lo)&(estimates<=hi))
    # 只用于描述冻结模型，看当前和额与静态听口如何共同影响实际选择。
    facts = data['x']
    share = facts[:,:,0]/np.maximum(facts[:,:,16],1)
    row = np.digitize(share,[.2,.3,.4])
    col = np.digitize(facts[:,:,17],[5,10,15])
    cells = []
    for view in (eligible,eligible&~draw,eligible&draw):
        table = []
        for i in range(4):
            for j in range(4):
                mask = view & (row==i) & (col==j)
                table.append(dict(n=int(mask.sum()),passed=int((mask & take).sum()),
                                  gain=float(delta[mask].mean()) if mask.any() else None))
        cells.append(table)
    ci = intervals(metrics,reps)
    np.testing.assert_allclose(ci['m7_a']['mean'],(delta*take).mean(),atol=1e-10)
    return dict(walls=len(a),hands=int(take.size),reps=reps,metrics=totals,groups=groups,ci=ci,cells=cells)


def run(root,parent,workers):
    torch.set_num_threads(1)
    start = time.monotonic()
    gate = load_gate(root,parent)
    data,stats = dataset(root,'test',parent)
    freeze = read(root/'freeze.json')
    for k in ['train','dev']:
        require(dataset(root,k,parent)[1] == freeze[k],"冻结后训练或开发档案变化")
    estimates,rule,error = predict(data,gate)
    take = estimates > 0
    live = verify_live(data,gate,parent,take,workers)
    r = summary(data,estimates,rule)
    np.savez_compressed(root/'predictions.npz',ids=data['ids'],estimated_delta=estimates,
                        pass_once=take,rule=rule,selected=select(data,take))
    r.update(model=freeze['model'],test=stats,live=live,error=error,seconds=time.monotonic()-start)
    dump(root/'summary.json',r)
    print('test',r['walls'],r['metrics'],live)
    for k in ('m7_a','m7_l2','a_l2','m7_ratio','hu_pp','gold_pp','eligible','take','keep',
              'draw_take','claim_take','high','edge'):
        print(k,r['groups'].get(k,{}).get('count',''),r['ci'][k])


if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('root',type=Path)
    p.add_argument('parent',type=Path)
    p.add_argument('--workers',type=int,default=8)
    args = p.parse_args()
    run(args.root,args.parent,args.workers)
