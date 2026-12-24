"""冻结后检查同起点估值与整副收益。独立重抽单位为自然墙，种子配对后在墙内平均。"""
import time

import numpy as np
import torch

from bridge import dump
from general_fit import target
from ppo import sha
from reliable_eval import reliability, wait
from replay_collect import (ARMS, BOARDS, DRAW, SEEDS, SPEC, SPLITS, codes, dataset, parser, setup)
from replay_fit import load, samples
from replay_play import BASES, CHOOSERS, NEW, POLICIES, TEACHERS, results
from simple_eval import ci_metrics
from small_data import require

RANDOM = 2026122415
CONTRASTS = [('memory','latest'),('explore','memory'),('explore','latest')]
GROUPS = dict(m14=TEACHERS,**{k:[k+str(s) for s in SEEDS] for k in ARMS})


def probe(d,models,draws=DRAW):
    # 保留 M14 三次各自未合并的预测。每个模型单独算误差，再对三个种子取均值。
    ids,y = d['ids'],target(d)
    estimates = dict(m14=d['teachers'])
    predictions = []
    for reader,gates in models:
        z = samples(d,reader)
        predictions.append([np.column_stack(g.predict(z)[1:]) for g in gates])
    for j,k in enumerate(ARMS):
        estimates[k] = np.stack([v[j] for v in predictions],axis=1)
    return probe_stats(ids,y,codes(d['obs'],ids),estimates,SPLITS['probe'][1],draws)


def probe_stats(ids,y,moves,estimates,n,draws):
    require(all(p.shape==(len(ids),len(SEEDS),2) and np.isfinite(p).all() for p in estimates.values()),
            '估值输入异常')
    first = (ids[:,9]&7)>0
    old = (ids[:,9]&56)>0
    small = ids[:,8]==1
    masks = dict(all=np.ones(len(y),bool),first=first,old_only=old&~first,
                 both=old&first,random=ids[:,9]==0,m12=(ids[:,9]&8)>0,m13=(ids[:,9]&48)>0,
                 no_draw=moves==21,to_discard=moves==20,small=small,
                 weak_small=small&(ids[:,10]==1),standard_small=small&(ids[:,10]==0))
    groups,metrics = {},{}
    walls,ix = np.unique(ids[:,0],return_inverse=True)
    def total(v):
        return np.bincount(ix,weights=v,minlength=len(walls))
    for key,m in masks.items():
        if not m.any():
            groups[key] = dict(n=0,models={})
            continue
        g = dict(n=int(m.sum()),walls=int((total(m)>0).sum()),actual=float(y[m].mean()),models={})
        loss = {}
        for k,raw in estimates.items():
            p,u = raw[:,:,0],raw[:,:,1]
            err = p-y[:,None]
            loss[k] = np.mean(err**2,axis=1)
            g['models'][k] = dict(pred=float(p[m].mean()),bias=float(err[m].mean()),
                                  rmse=float(np.sqrt(loss[k][m].mean())),
                                  rate=float((p[m]>SPEC['penalty']*u[m]).mean()))
        for a,b in [*CONTRASTS,*[(arm,'m14') for arm in ARMS]]:
            metrics[f'{key}_{a}_vs_{b}'] = total((loss[a]-loss[b])*m),total(m)
        groups[key] = g
    return dict(n=n,walls=len(walls),roots=len(y),groups=groups,draws=draws,
                ci=ci_metrics(metrics,draws,RANDOM,extra_zeros=n-len(walls)))


def summarize(d,draws=DRAW):
    y = d['results']
    scores,tables,metrics = {},{},{}
    for name in [*POLICIES,*GROUPS]:
        cols = [POLICIES.index(k) for k in GROUPS.get(name,[name])]
        scores[name] = (y[:,:,cols,0]/6.).mean(2)
        tables[name] = dict(net=float(scores[name].mean()),
             **{k:float(y[:,:,cols,i].mean()) for i,k in
                enumerate(('hu','gold','big','flower','dealt_in'),1)})
    n = len(y)
    denom = np.full(n,4)
    def add(key,diff):
        require(diff.shape==(n,4) and key not in metrics,'配对统计重复或形状异常')
        metrics[key] = diff.sum(1),denom
    for name in [*ARMS,*NEW,'m14']:
        for other in (BASES if name in ARMS else ['pure','pool','a']):
            add(name+'_vs_'+other,scores[name]-scores[other])
    for a,b in CONTRASTS:
        for suffix in ['',*map(str,SEEDS)]:
            key,ref = a+suffix,b+suffix
            add(key+'_vs_'+ref,scores[key]-scores[ref])
    for arm in ARMS:
        for k,ref in zip(GROUPS[arm],TEACHERS,strict=True):
            add(k+'_vs_'+ref,scores[k]-scores[ref])
    ci = ci_metrics(metrics,draws,RANDOM)
    parts,details = {},{}
    for name in [*CHOOSERS,*GROUPS]:
        names = GROUPS.get(name,[name])
        j = [CHOOSERS.index(k) for k in names]
        p = d['pred'][:,:,j,0]
        kind,old,new,sm = np.moveaxis(d['changes'][:,:,j,:],3,0)
        change = kind>=0
        gain = np.stack([scores[k]-scores['a'] for k in names],axis=2)
        require((gain[~change]==0).all(),'未改打出现分差')
        special = (old==2)&(new==1)
        masks = dict(all=change,small=sm==1,to_discard=(old==2)&(new==0),
                     no_draw=special,hu=kind==3,response=kind==1,discard=kind==0,other=kind==2,
                     rest=change&(sm!=1),outside=change&~special)
        selected,parts[name] = {},{}
        for k,m in masks.items():
            contribution = (gain*m).mean(2)
            parts[name][k] = contribution
            selected[k] = dict(n=int(m.sum()),rate=float(m.mean()),gain=float(contribution.mean()),
                               bias=float((p[m]-gain[m]).mean()) if m.any() else None,
                               actual=float(gain[m].mean()) if m.any() else None,
                               pred=float(p[m].mean()) if m.any() else None)
        selected['all'].update(reliability(gain,p,change))
        np.testing.assert_allclose(parts[name]['all'],scores[name]-scores['a'],atol=1e-9)
        for k,h in [('small','rest'),('no_draw','outside')]:
            np.testing.assert_allclose(parts[name][k]+parts[name][h],parts[name]['all'],atol=1e-9)
        details[name] = selected
        if name in [*GROUPS,'m12','pure','pool']:
            metrics = {name+'_'+k+'_gain':(v.sum(1),denom) for k,v in parts[name].items()}
            metrics[name+'_bias'] = ((p-gain)*change).sum((1,2)),change.sum((1,2))
            ci.update(ci_metrics(metrics,draws,RANDOM+1))
    metrics = {}
    for a,b in [*CONTRASTS,*[(k,ref) for k in ARMS for ref in ('m14','pure','pool')]]:
        for k in ('small','rest','no_draw','outside','to_discard'):
            add(f'{a}_vs_{b}_{k}',parts[a][k]-parts[b][k])
    ci.update(ci_metrics(metrics,draws,RANDOM+2))
    return dict(n=n,seats=n*4,draws=draws,totals=tables,ci=ci,details=details)


def run(root,follow):
    torch.set_num_threads(1)
    models = load(root)
    meta = dict(design=setup(root),freeze=sha(root/'freeze.json'))
    wait(root,'probe',follow)
    t = time.monotonic()
    diagnostic = probe(dataset(root,'probe'),models)
    dump(root/'diagnostic.json',dict(**meta,source=sha(root/'probe/done.json'),
         seconds=time.monotonic()-t,summary=diagnostic))
    print('probe',diagnostic['roots'],diagnostic['groups']['all'],flush=True)
    for key in BOARDS:
        wait(root,key,follow)
        t = time.monotonic()
        s = summarize(results(root,key))
        dump(root/(key+'-summary.json'),dict(**meta,source=sha(root/key/'done.json'),
             eval=sha(root/'evaluation.json'),seconds=time.monotonic()-t,summary=s))
        print(key,s['ci']['memory_vs_latest'],s['ci']['explore_vs_memory'],flush=True)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    run(args.root,args.follow)
