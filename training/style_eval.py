"""M14 冻结后统计。公共评测墙先合四座及三个种子，再做配对整墙重抽。"""
import time

import numpy as np
import torch

from bridge import dump
from general_fit import target
from ppo import sha
from reliable_eval import wait
from reliable_fit import inputs
from simple_eval import ci_metrics
from small_data import require
from style_collect import (BOARDS, DRAW, SEEDS, SPLITS, TAGS, WIDTH, dataset, engines,
                           history, parser, public, setup)
from style_fit import behavior, extend, load
from style_play import BASES, CHOOSERS, NEW, POLICIES, results

RANDOM = 2026122414


def auc(truth,score):
    _,ix,freq = np.unique(score,return_inverse=True,return_counts=True)
    rank = (np.cumsum(freq)-(freq-1)/2)[ix]
    pos = truth.sum()
    if not 0<pos<len(truth):
        return None
    return float((rank[truth].sum()-pos*(pos+1)/2)/(pos*(len(truth)-pos)))


def recognition(ids,p):
    label,step = ids[:,2],ids[:,3]
    result = {}
    for key,m in [('all',step>=1),('first',step==1),('early',(step>=2)&(step<=4)),
                  ('middle',(step>=5)&(step<=9)),('late',step>=10)]:
        truth = label[m]
        weak = truth==1
        predicted = p[m].argmax(1)
        matrix = np.bincount(4*truth+predicted,minlength=16).reshape(4,4)
        count = np.bincount(truth,minlength=4)
        w = p[m,1]
        result[key] = dict(n=len(truth),counts=count.tolist(),majority=float(count.max()/len(truth)),
                           accuracy=float((predicted==truth).mean()),matrix=matrix.tolist(),
                           weak_auc=auc(weak,w),weak_brier=float(np.mean((weak-w)**2)),
                           weak_constant=float(np.var(weak)),
                           weak_recall=float((w[weak]>.5).mean()),
                           false_weak=float((w[truth==0]>.5).mean()))
    return result


def probe(d,models,draws=DRAW):
    ids = d['ids']
    y = target(d)
    data = inputs(d)
    signals = behavior(public(d['obs']))
    forecast = dict(pure=d['old'][:,0,0],pool=d['old'][:,1,0])
    for seed,(reader,base,style) in zip(SEEDS,models,strict=True):
        p = reader.predict(signals)
        for name,net,q in [('base',base,None),('style',style,p)]:
            forecast[name+str(seed)] = net.predict(extend(data,d['old'],q))[1]
    # 逐模型算误差再取平均，避免把三个策略当作一个合并预测器。
    values = {k:forecast[k][:,None] for k in ('pure','pool')}
    for k in TAGS:
        values[k] = np.column_stack([forecast[k+str(s)] for s in SEEDS])
    ids0,ix = np.unique(ids[:,0],return_inverse=True)
    def total(v):
        return np.bincount(ix,weights=v,minlength=len(ids0))
    weak,standard = ids[:,10]==1,ids[:,10]==0
    mask = dict(all=np.ones(len(y),bool),first=ids[:,9]<=3,different=np.isin(ids[:,9],[1,2]),
                weak=weak,standard=standard,weak_small=weak&(ids[:,8]==1),
                standard_small=standard&(ids[:,8]==1))
    groups,metrics = {},{}
    for key,m in mask.items():
        g = dict(n=int(m.sum()),actual=float(y[m].mean()),models={})
        loss = {}
        for k,p in values.items():
            err = p-y[:,None]
            loss[k] = (err**2).mean(1)
            g['models'][k] = dict(pred=float(p[m].mean()),bias=float(err[m].mean()),
                                  rmse=float(np.sqrt(loss[k][m].mean())))
        for k in ('base','pure','pool'):
            metrics[key+'_vs_'+k] = total((loss['style']-loss[k])*m),total(m)
        groups[key] = g
    return dict(groups=groups,ci=ci_metrics(metrics,draws,RANDOM,
                extra_zeros=SPLITS['probe'][1]-len(ids0)))


def diagnostic(root,models,workers):
    d = dataset(root,'probe')
    start,n = SPLITS['probe']
    tools = engines(root)
    # 同一批诊断墙重走完整 A 主线，测每个决策的识别力，包含不会改打的局面。
    blocks = [history(tools,start+i,workers) for i in range(0,n,WIDTH)]
    ids,views = [np.concatenate([q[k] for q in blocks]) for k in ['ids','views']]
    ix = np.lexsort((ids[:,3],ids[:,0]))
    ids,views = ids[ix],views[ix]
    order = ids[:,0]*2048+ids[:,3]
    require((np.diff(order)>0).all(),'同墙次序不唯一')
    ix = np.searchsorted(order,d['ids'][:,0]*2048+d['ids'][:,11])
    np.testing.assert_array_equal(ids[ix],d['ids'][:,[0,1,10,11]])
    np.testing.assert_array_equal(views[ix],public(d['obs']))
    signals = behavior(views)
    by_seed = {str(seed):recognition(ids,r.predict(signals))
               for seed,(r,_,_) in zip(SEEDS,models,strict=True)}
    return dict(rows=len(ids),readers=by_seed,**probe(d,models))


def group_names(name):
    return [name+str(seed) for seed in SEEDS] if name in TAGS else [name]


def summarize(d,draws=DRAW):
    y = d['results']
    scores,tables,ci_input = {},{},{}
    for name in [*POLICIES,*TAGS]:
        cols = [POLICIES.index(k) for k in group_names(name)]
        scores[name] = (y[:,:,cols,0]/6.).mean(2)
        tables[name] = dict(net=float(scores[name].mean()),
             **{k:float(y[:,:,cols,i].mean()) for i,k in
                enumerate(('hu','gold','big','flower','dealt_in'),1)})
    n = len(y)
    denom = np.full(n,4)
    def add(key,diff):
        ci_input[key] = diff.sum(1),denom
    for name in [*TAGS,*NEW]:
        for other in (BASES if name in TAGS else ['pure','pool','m11']):
            add(name+'_vs_'+other,scores[name]-scores[other])
    for suffix in ['',*map(str,SEEDS)]:
        a,b = 'base'+suffix,'style'+suffix
        add(b+'_vs_'+a,scores[b]-scores[a])
    add('pool_vs_pure',scores['pool']-scores['pure'])
    ci = ci_metrics(ci_input,draws,RANDOM)
    parts,details = {},{}
    for name in ['m12','pure','pool',*TAGS,*NEW]:
        names = group_names(name)
        j = [CHOOSERS.index(k) for k in names]
        p = d['pred'][:,:,j,0]
        kind,old,new,sm = np.moveaxis(d['changes'][:,:,j,:],3,0)
        change = kind>=0
        gain = np.stack([scores[k]-scores['a'] for k in names],axis=2)
        require((gain[~change]==0).all(),'未改动时分叉')
        selected = {}
        parts[name] = {}
        masks = dict(all=change,small=sm==1,to_discard=(old==2)&(new==0),
                     no_draw=(old==2)&(new==1),hu=kind==3,response=kind==1,
                     discard=kind==0,other=kind==2,rest=change&(sm!=1))
        for k,m in masks.items():
            g = (gain*m).mean(2)
            parts[name][k] = g
            selected[k] = dict(n=int(m.sum()),rate=float(m.mean()),gain=float(g.mean()),
                               bias=float((p[m]-gain[m]).mean()) if m.any() else None,
                               actual=float(gain[m].mean()) if m.any() else None,
                               pred=float(p[m].mean()) if m.any() else None)
        np.testing.assert_allclose(parts[name]['all'],scores[name]-scores['a'],atol=1e-9)
        details[name] = selected
        if name not in NEW:
            metrics = {name+'_'+k+'_gain':(part.sum(1),denom) for k,part in parts[name].items()}
            metrics[name+'_bias'] = ((p-gain)*change).sum((1,2)),change.sum((1,2))
            ci.update(ci_metrics(metrics,draws,RANDOM+1))
    ci_input = {}
    for b in ['base','pool','pure']:
        for k in ('small','rest','to_discard'):
            add('style_vs_'+b+'_'+k,parts['style'][k]-parts[b][k])
    ci.update(ci_metrics(ci_input,draws,RANDOM+2))
    return dict(n=n,seats=n*4,draws=draws,totals=tables,ci=ci,details=details)


def run(root,workers,follow):
    torch.set_num_threads(1)
    models = load(root)
    meta = dict(design=setup(root),freeze=sha(root/'freeze.json'))
    wait(root,'probe',follow)
    t = time.monotonic()
    probe_data = diagnostic(root,models,workers)
    dump(root/'diagnostic.json',dict(**meta,source=sha(root/'probe/done.json'),
         seconds=time.monotonic()-t,summary=probe_data))
    print('recognition',[(k,g['all']['accuracy'],g['all']['weak_auc'])
                         for k,g in probe_data['readers'].items()],flush=True)
    for key in BOARDS:
        wait(root,key,follow)
        t = time.monotonic()
        s = summarize(results(root,key))
        dump(root/(key+'-summary.json'),dict(**meta,source=sha(root/key/'done.json'),
             eval=sha(root/'evaluation.json'),seconds=time.monotonic()-t,summary=s))
        print(key,s['ci']['style_vs_pool'],s['ci']['style_vs_pure'],s['ci']['style_vs_base'],flush=True)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    run(args.root,args.workers,args.follow)
