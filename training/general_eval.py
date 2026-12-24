"""M12 先锁定模型，独立分支诊断与整场结果分别报告，按墙做配对重抽。"""
import time

import numpy as np
import torch

from bridge import dump
from general_collect import SPLITS, TYPES, actions, dataset, design, parser, setup
from general_fit import inputs, load_pair, target
from general_play import BOARDS, POLICIES, load_results
from ppo import sha
from simple_eval import ci_metrics
from small_data import read, require

SEED = 2026122412
RATES = ['hu','gold','big','flower','dealt_in']
COMPARE = [('m12','m11'),('m12','m7'),('m12','a'),('m12','l2'),('m12','hu'),
           ('hu','a'),('hu','m7'),('hu','blind_hu'),('blind_hu','a'),('nonhu','a'),
           ('m7','a'),('m11','m7'),('a','l2'),('m7','l2'),('m11','l2')]


def summarize(d,draws):
    y,h,change,forecast = [d[k] for k in ('results','hu','change','prediction')]
    v = {k:y[:,:,i] for i,k in enumerate(POLICIES)}
    score = {k:a[:,:,0]/6. for k,a in v.items()}
    base = score['a']
    all_seats = np.ones_like(base,bool)
    n = int(base.size)
    small = h[:,:,1].astype(bool)
    can = h[:,:,0].astype(bool)
    draw = h[:,:,2].astype(bool)
    seven,chosen,blind = [h[:,:,j].astype(bool) for j in (3,4,5)]
    kind = change[:,:,0]
    delta = score['m12']-base
    wait = d['continue_out'][:,:,0]/6.-base
    totals,metrics = {},{}
    for k,a in v.items():
        totals[k] = dict(net=float(score[k].mean()),total=float(score[k].sum()),
                         **{r:float(a[:,:,i].mean()) for i,r in enumerate(RATES,1)})

    def add(key,values,mask=all_seats):
        require(key not in metrics and mask.shape==values.shape==base.shape,'分母错误')
        metrics[key] = ((values*mask).sum(1),mask.sum(1))

    for a,b in COMPARE:
        add(a+'_'+b,score[a]-score[b])
    add('hu_small',wait*chosen*small)
    add('hu_other',wait*chosen*~small)
    add('blind_small',wait*blind*small)
    add('small_vs_blind',wait*small*(chosen.astype(int)-blind))
    add('small_vs_m7',wait*small*(chosen.astype(int)-seven))
    add('actual_small',delta*((kind==3)&small))
    add('always_small',wait*small)
    # 按整面墙联合重抽，保留四个座次间的相关性。
    ci = ci_metrics(metrics,draws,SEED)
    metrics = {}
    groups = {}
    for j,k in enumerate(TYPES):
        mask = kind==j
        add(k+'_gain',delta*mask)
        add(k+'_conditional',delta,mask)
        groups[k] = dict(n=int(mask.sum()),sum=float(delta[mask].sum()),
                         predicted=float(forecast[:,:,0][mask].mean()) if mask.any() else None)
    np.testing.assert_allclose(sum(g['sum'] for g in groups.values()),delta.sum(),atol=1e-8)
    moves = {}
    for old,new in np.unique(change[kind>=0,1:],axis=0):
        mask = (change[:,:,1]==old)&(change[:,:,2]==new)
        moves[f'{old}_{new}'] = dict(n=int(mask.sum()),total=float(delta[mask].sum()))
    # 复查 M6 中六个模型一致少吃碰的现象。以实战首次分歧分解贡献。
    for a,label in [(5,'chi_pass'),(6,'peng_pass')]:
        mask = (change[:,:,1]==a)&(change[:,:,2]==9)
        add(label+'_gain',delta*mask)
        add(label+'_conditional',delta,mask)
    cases = {}
    for k,mask in dict(all=can,small=small,seven=seven,chosen_small=chosen&small,
            chosen_claim=chosen&small&~draw,chosen_draw=chosen&small&draw,
            chosen_large=chosen&~small,blind_small=blind&small,blind_large=blind&~small,
            both=chosen&seven,only_m7=seven&~chosen,only_model=small&chosen&~seven,
            decline=small&~chosen,actual_small_pass=(kind==3)&small).items():
        add('wait_'+k,wait,mask)
        cases[k] = dict(n=int(mask.sum()),walls=int(mask.any(1).sum()),
                        sum=float(wait[mask].sum()),wins=int((wait[mask]>0).sum()),
                        losses=int((wait[mask]<0).sum()),
                        predicted=float(forecast[:,:,1][mask].mean()) if mask.any() else None)
    ci.update(ci_metrics(metrics,draws,SEED+1))
    require(np.isclose(ci['hu_small']['mean']+ci['hu_other']['mean'],ci['hu_a']['mean'])
            and np.isclose(ci['nonhu_a']['mean']+ci['hu_gain']['mean'],ci['m12_a']['mean']),
            '贡献核验失败')
    return dict(walls=len(base),seats=n,totals=totals,ci=ci,cases=cases,changes=groups,moves=moves,
                m11_change=int(d['eleven'][:,:,0].sum()),m11_pass=int(d['eleven'][:,:,1].sum()),
                actual_changed=int((kind>=0).sum()),recovered=ci['hu_small']['ci95'][0]>0,
                better=ci['m12_m11']['ci95'][0]>0,draws=draws)


def diagnostic(d,full,blind,draws):
    y = target(d)
    original = (d['out'][:,0,1,0]-d['out'][:,0,0,0])/6.
    ids = d['ids']
    walls,ix = np.unique(ids[:,0],return_inverse=True)
    groups = {k:ids[:,3]==j for j,k in enumerate(TYPES)}
    acts = actions(d['obs'])
    row = np.arange(len(ids))
    hu = groups['hu']
    small = ids[:,8]==1
    groups.update(all=np.ones(len(row),bool),small=small,other_hu=hu&~small,
        nonhu=~hu,consensus=ids[:,6]==1,
        eat_to_pass=(acts[row,ids[:,4],5]>0)&(acts[row,ids[:,5],9]>0))
    require((ids[:,6]!=2).all(),'诊断集不应随机替代')
    metrics = {}
    def add(key,m,value):
        def wall(w):
            return np.bincount(ix,weights=w,minlength=len(walls))
        metrics[key]=(wall(value*m),wall(m))
    results = {}
    predictions = {k:net.predict(inputs(d,k=='full')) for k,net in [('full',full),('blind',blind)]}
    for k,m in groups.items():
        add(k+'_all',m,y)
        group = dict(n=int(m.sum()),walls=len(np.unique(ids[m,0])),
                     rmse_zero=float(np.sqrt(np.mean(y[m]**2))) if m.any() else None)
        for label,net in [('full',full),('blind',blind)]:
            pred = predictions[label]
            take = pred>net.p['margin']
            name = k+'_'+label
            add(name,m,take*y)
            add(name+'_raw',m,take*original)
            add(name+'_zero',m,(pred>0)*y)
            add(name+'_conditional',m&take,y)
            group[label] = dict(take=int((m&take).sum()),without_margin=int((m&(pred>0)).sum()),
                rmse=float(np.sqrt(np.mean((pred[m]-y[m])**2))) if m.any() else None)
        results[k] = group
    ci = ci_metrics(metrics,draws,SEED+2,extra_zeros=SPLITS['probe'][1]-len(walls))
    return dict(walls=len(walls),roots=len(y),pairs=int(ids[:,7].sum()),groups=results,ci=ci)


def evaluate(root,follow=False):
    torch.set_num_threads(1)
    signature = setup(root)
    full,blind = load_pair(root)
    draws = design(root)['draws']
    t = time.monotonic()
    diag = diagnostic(dataset(root,'probe'),full,blind,draws)
    dump(root/'diagnostic.json',dict(design=signature,freeze=sha(root/'freeze.json'),
         source=sha(root/'probe/done.json'),summary=diag,seconds=time.monotonic()-t))
    for key in ('all','small','nonhu','consensus'):
        print(key,diag['groups'][key],diag['ci'][key+'_full'],flush=True)
    for key in BOARDS:
        if follow:
            since = time.monotonic()
            while not (root/key/'done.json').exists():
                require(time.monotonic()-since<1800,'等待正式评测超时')
                time.sleep(4)
        t = time.monotonic()
        summary = summarize(load_results(root,key),draws)
        dump(root/(key+'-summary.json'),dict(design=signature,freeze=sha(root/'freeze.json'),
             source=sha(root/key/'done.json'),summary=summary,seconds=time.monotonic()-t))
        print(key,summary['actual_changed'],summary['ci']['m12_m11'],summary['ci']['hu_small'],flush=True)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    evaluate(args.root,args.follow)
