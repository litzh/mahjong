"""M16 可信度与实战评测。按相同原墙配对，保留每个策略自己的触发分母。"""
import time

import numpy as np
import torch

import replay_play
from bridge import dump
from general_fit import target
from ppo import sha
from reliable_eval import wait
from simple_eval import ci_metrics
from small_data import require
from trust_collect import (ARMS, BOARDS, CAL, DRAW, MAIN, NEW, ORIGINS, PROBE, RANDOM,
                           SPEC, SPLITS, STRESS, WIDTH, dataset, parser, setup)
from trust_play import CHOOSERS, POLICIES, results

BOOT = 2026122416
GROUPS = dict(m14=replay_play.TEACHERS,m15=MAIN,latest=replay_play.NEW[0::3],
              memory=replay_play.NEW[1::3],**{k:[k+s for s in CAL] for k in ARMS})
BASES = ['pure','pool','m14','m15','a','l2','latest','memory']
STRESSED = [arm+'stress' for arm in ARMS]
KEYS = ['pure','pool','m14','m15',*ARMS,STRESS,*STRESSED]
PRIMARY = [('current','prior'),('wide','current')]
PAIRS = [*PRIMARY,('wide','prior')]
STRESS_PAIRS = [*[(a,STRESS) for a in STRESSED],
                *[(a+'stress',b+'stress') for a,b in PAIRS]]
CONTRASTS = [*PAIRS,*[(a,'m15') for a in ARMS],*STRESS_PAIRS]


def names(key):
    return GROUPS.get(key,[key])


def large_loss(p,y):
    return (y<0)&(p-y>=SPEC['shortfall'])


def describe(p,u,y,m):
    n = int(m.sum())
    if not n:
        return dict(n=0,rate=0.,gain=0.,risk=None,bias=None,actual=None,pred=None,rmse=None)
    err = p[m]-y[m]
    return dict(n=n,rate=n/m.size,gain=float(y[m].sum()/m.size),
                pred=float(p[m].mean()),actual=float(y[m].mean()),bias=float(err.mean()),
                rmse=float(np.sqrt(np.mean(err**2))),spread=float(u[m].mean()),
                loss=float((y[m]<0).mean()),risk=float(large_loss(p[m],y[m]).mean()))


def directions(p,u,y,active,code):
    # 同方向可能在同一墙的多个座位出现，按不同自然墙计入门槛。
    stats = {}
    for v in np.unique(code[active]):
        m = active&(code==v)
        walls = int(m.any(axis=(1,2)).sum())
        d = describe(p,u,y,m)
        d.update(walls=walls,severe=walls>=SPEC['min_walls'] and d['bias']>=SPEC['group_gap'])
        stats[str(v)] = d
    return stats


def summarize(d,draws=DRAW):
    n = len(d['walls'])
    outcomes = d['results']
    scores,totals = {},{}
    for k in [*POLICIES,*GROUPS]:
        cols = [POLICIES.index(v) for v in names(k)]
        scores[k] = (outcomes[:,:,cols,0]/6.).mean(2)
        totals[k] = dict(net=float(scores[k].mean()),**{name:float(outcomes[:,:,cols,j].mean())
                     for j,name in enumerate(('hu','gold','big','flower','dealt_in'),1)})
    metrics = {}
    denom = np.full(n,4)
    pairs = [*PAIRS,*[(a,b) for a in ARMS for b in BASES],*STRESS_PAIRS]
    for i,s in enumerate(CAL):
        pairs.extend([(a+s,b+s) for a,b in PAIRS])
        pairs.extend([(k+s,MAIN[i]) for k in ARMS])
    for a,b in pairs:
        metrics[a+'_vs_'+b] = (scores[a]-scores[b]).sum(1),denom
    ci = ci_metrics(metrics,draws,BOOT)
    metrics,delta,details,by_action = {},{},{},{}
    contributions = {}
    for k in dict.fromkeys([*KEYS,*MAIN,*NEW,*replay_play.TEACHERS,'latest','memory']):
        cols = [CHOOSERS.index(v) for v in names(k)]
        p,u,_,tile = np.moveaxis(d['pred'][:,:,cols,:],3,0)
        kind,old,new,sm = np.moveaxis(d['changes'][:,:,cols,:],3,0)
        gain = np.stack([scores[v]-scores['a'] for v in names(k)],axis=2)
        active = kind>=0
        require((gain[~active]==0).all(),'未触发时分差异常')
        code = 10*old+new
        bad = active&large_loss(p,gain)
        high = active&(p>=SPEC['high'])
        masks = dict(all=active,high=high,small=sm==1,other=active&(sm!=1),
                     to_gang=code==2,lai=(code==2)&(tile==2),pi=(code==2)&(tile==1),
                     to_discard=code==20,no_draw=code==21,
                     close=active&(p<2*u),confident=active&(p>=2*u))
        g = {label:describe(p,u,gain,m) for label,m in masks.items()}
        g['events'] = dict(n=int(bad.sum()),rate=float(bad.mean()))
        details[k] = g
        if len(cols)==1:
            by_action[k] = directions(p,u,gain,active,code)
        np.testing.assert_allclose(g['all']['gain'],totals[k]['net']-totals['a']['net'],atol=1e-9)
        if k in KEYS:
            metrics[k+'_bias'] = ((p-gain)*active).sum((1,2)),active.sum((1,2))
            metrics[k+'_event'] = bad.mean(2).sum(1),denom
            metrics[k+'_rate'] = active.mean(2).sum(1),denom
            metrics[k+'_high_bias'] = ((p-gain)*high).sum((1,2)),high.sum((1,2))
            contributions[k] = {q:(gain*masks[q]).mean(2).sum(1)
                                for q in ('to_gang','small','other')}
    for a,b in CONTRASTS:
        for suffix in ['_bias','_event','_rate']:
            delta[a+'_vs_'+b+suffix] = a+suffix,b+suffix
    ci.update(ci_metrics(metrics,draws,BOOT+1,ratio_diffs=delta))
    metrics = {}
    for a,b in CONTRASTS:
        for q in contributions[a]:
            metrics[f'{a}_vs_{b}_{q}'] = contributions[a][q]-contributions[b][q],denom
    ci.update(ci_metrics(metrics,draws,BOOT+2))
    return dict(n=n,seats=n*4,draws=draws,totals=totals,details=details,ci=ci,actions=by_action)


def probe(d,draws=DRAW):
    ids,forecast = d['ids'],d['pred']
    y = target(d)
    n = len(d['screen'])
    first = (ids[:,9,None]&(1<<np.arange(len(PROBE))))>0
    walls,idx = np.unique(ids[:,0],return_inverse=True)
    def total(v):
        return np.bincount(idx,weights=v.sum(1),minlength=len(walls))
    stats,metrics,delta = {},{},{}
    # 同起点用原 M15 自己选择的局面。另看各新策略实际第一次触发时的估值。
    for k in ['m15',*ARMS,STRESS,*STRESSED,*MAIN,*NEW[:9]]:
        cols = [PROBE.index(v) for v in names(k)]
        ref = [j if j<4 else (j-4)//3 for j in cols]
        p,u = np.moveaxis(forecast[:,cols,:],2,0)
        gain = np.broadcast_to(y[:,None],p.shape)
        own = first[:,cols]
        same = first[:,ref]
        selected = {}
        for label,m in dict(own=own,same=same,high=own&(p>=SPEC['high']),
                            close=own&(p<2*u),confident=own&(p>=2*u)).items():
            g = describe(p,u,gain,m)
            # 同一面墙可来自多个模型。每个模型在每面墙至多一处首改。
            g['rate'] = g['n']/(n*len(cols))
            g['gain'] = float(gain[m].sum()/(n*len(cols)))
            selected[label] = g
        stats[k] = selected
        if k in ['m15',*ARMS,STRESS,*STRESSED]:
            metrics[k+'_bias'] = total((p-gain)*own),total(own)
            metrics[k+'_mse'] = total(((p-gain)**2)*same),total(same)
    for a,b in CONTRASTS:
        for suffix in ('_bias','_mse'):
            delta[a+'_vs_'+b+suffix] = a+suffix,b+suffix
    ci = ci_metrics(metrics,draws,BOOT+3,extra_zeros=n-len(walls),ratio_diffs=delta)
    return dict(n=n,roots=len(ids),walls=len(walls),draws=draws,stats=stats,ci=ci)


def excluded(root):
    # 162 号与压力组共用一套探索抽样，单独记录仅因压力组首改被排除的预抽时刻。
    raw = dataset(root,'162')['candidates']
    start,n = SPLITS['162']
    extra = []
    for i in range(0,n,WIDTH):
        rng = np.random.default_rng([RANDOM,start+i,2])
        extra.append(np.column_stack([rng.integers(1,5,WIDTH),rng.integers(5,15,WIDTH)]))
    random = np.concatenate(extra)
    return int(((raw[:,9]==16)&(raw[:,11,None]==random[raw[:,0]-start]).any(1)).sum())


def run(root,follow):
    torch.set_num_threads(1)
    meta = dict(design=setup(root),freeze=sha(root/'freeze.json'))
    wait(root,'probe',follow)
    t = time.monotonic()
    summary = probe(dataset(root,'probe'))
    dump(root/'diagnostic.json',dict(**meta,source=sha(root/'probe/done.json'),excluded=excluded(root),
                                     seconds=time.monotonic()-t,summary=summary))
    print('probe',summary['roots'],flush=True)
    for key in BOARDS:
        wait(root,key,follow)
        t = time.monotonic()
        s = summarize(results(root,key))
        if key=='weak':
            s['preserved'] = {k:s['ci'][k+'_vs_m15']['lower95']>-SPEC['weak_margin'] for k in ARMS}
        dump(root/(key+'-summary.json'),dict(**meta,source=sha(root/key/'done.json'),
             eval=sha(root/'evaluation.json'),seconds=time.monotonic()-t,summary=s))
        print(key,[(k,s['totals'][k]['net'],s['details'][k]['all']['bias'])
                   for k in ['m15',*ARMS]],flush=True)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    run(args.root,args.follow)
