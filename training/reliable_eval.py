"""M13 共同起点诊断与完整实战分开。重复和四座在原墙上聚合后重抽。"""
import time

import numpy as np
import torch

from bridge import dump
from general_collect import TYPES
from general_fit import target
from ppo import sha
from reliable_collect import ARMS, BINS, SPLITS, THRESHOLD, dataset, parser, setup
from reliable_fit import inputs, load_models
from reliable_play import BOARDS, POLICIES, CHOOSERS, load_results
from simple_eval import ci_metrics
from small_data import read, require

SEED = 2026122413
DRAWS = 20000
CORE = ['m12','pure','pool']
BANDS = ['nonpos','tiny','low','mid','high']
BASES = ['m12','m11','m7','a','l2']


def band_id(pred):
    return np.searchsorted(np.array(BINS),pred,side='left')


def reliability(y,pred,mask):
    """相同集合内的总体高估量与分箱绝对误差。按起点计票。"""
    n = int(mask.sum())
    if not n:
        return dict(n=0)
    p = pred[mask]
    v = y[mask]
    bins = {}
    ece = 0.
    for i,k in enumerate(BANDS):
        m = band_id(p)==i
        if not m.any():
            bins[k] = dict(n=0)
        else:
            bins[k] = dict(n=int(m.sum()),pred=float(p[m].mean()),actual=float(v[m].mean()))
            ece += abs((p[m]-v[m]).sum())/n
    return dict(n=n,pred=float(p.mean()),actual=float(v.mean()),bias=float((p-v).mean()),
                rmse=float(np.sqrt(((p-v)**2).mean())),ece=float(ece),bins=bins)


def probe(d,models,draws=DRAWS):
    z = inputs(d)
    y = target(d)
    ids = d['ids']
    walls,ix = np.unique(ids[:,0],return_inverse=True)
    pred = dict(m12=d['prior'].astype(float))
    spreads = {}
    for k,model in zip(ARMS,models,strict=True):
        pred[k+'_raw'],pred[k],spreads[k] = model.predict(z)
    result = {}
    metrics = {}
    def total(a):
        return np.bincount(ix,weights=a,minlength=len(walls))
    first = ids[:,9]==0
    groups = dict(first=first,hu=ids[:,9]==1,random=ids[:,9]==2,
                  all=np.ones(len(y),bool),nonhu=ids[:,3]!=3)
    if (ids[:,10]==1).any():
        groups['weak_first'] = first&(ids[:,10]==1)
    for label,m in groups.items():
        result[label] = {k:reliability(y,p,m) for k,p in pred.items()}
        for k,p in pred.items():
            metrics[label+'_'+k] = total((p-y)*m),total(m)
        for k in ARMS:
            raw = pred[k+'_raw']
            loss = (pred[k]-y)**2-(raw-y)**2
            metrics[label+'_'+k+'_mse_diff'] = total(loss*m),total(m)
            metrics[label+'_'+k+'_vs12'] = total(((pred[k]-y)**2-(pred['m12']-y)**2)*m),total(m)
        diff = (pred['pool']-y)**2-(pred['pure']-y)**2
        metrics[label+'_pool_vs_pure_mse'] = total(diff*m),total(m)
    ci = ci_metrics(metrics,draws,SEED,extra_zeros=SPLITS['probe'][1]-len(walls))
    return dict(roots=len(y),walls=len(walls),groups=result,ci=ci)


def summarize(d,draws=DRAWS):
    result,flags = d['results'],d['prior_flags']
    net = {k:result[:,:,i,0]/6. for i,k in enumerate(POLICIES)}
    totals = {}
    for j,k in enumerate(POLICIES):
        totals[k] = dict(net=float(net[k].mean()),total=float(net[k].sum()),
              **{name:float(result[:,:,j,m].mean()) for m,name in enumerate(
                  ('hu','gold','big','flower','dealt_in'),1)})
    mask = np.ones_like(net['a'],bool)
    metrics = {}

    def add(name,y,m=mask):
        require(name not in metrics and y.shape==mask.shape==m.shape,'统计形状或命名冲突')
        metrics[name] = ((y*m).sum(1),m.sum(1))

    for k in ARMS:
        for b in BASES:
            add(k+'_vs_'+b,net[k]-net[b])
        add(k+'_vs_raw',net[k]-net[k+'_raw'])
        add(k+'_vs_cal',net[k]-net[k+'_cal'])
        add(k+'_cal_vs_raw',net[k+'_cal']-net[k+'_raw'])
    add('pool_vs_pure',net['pool']-net['pure'])
    add('m12_vs_m11',net['m12']-net['m11'])
    add('m12_vs_a',net['m12']-net['a'])
    ci = ci_metrics(metrics,draws,SEED)
    # 大量稀疏分组分别计算，避免生成数万行的宽联合抽样矩阵。
    details = {}
    for j,k in enumerate(CHOOSERS):
        metrics = {}
        c,p = d['changes'][:,:,j],d['pred'][:,:,j]
        kind,old,new,small = np.moveaxis(c,2,0)
        picked = kind>=0
        y = net[k]-net['a']
        err = p[:,:,0]-y
        summary = reliability(y,p[:,:,0],picked)
        summary.update(rate=float(picked.mean()),uncertainty=float(p[:,:,1][picked].mean())
                       if picked.any() else None)
        if k in CORE:
            for name,m in dict(all=picked,**{label:kind==i for i,label in enumerate(TYPES)},
                    small=small==1,chi_pass=(old==5)&(new==9),peng_pass=(old==6)&(new==9),
                    skip_draw=(old==2)&(new==1)).items():
                add(k+'_'+name+'_gain',y*m)
                add(k+'_'+name+'_value',y,m)
                add(k+'_'+name+'_bias',err,m)
                summary[name] = reliability(y,p[:,:,0],m)
            for i,b in enumerate(BANDS):
                m = picked&(band_id(p[:,:,0])==i)
                add(k+'_bin_'+b,y,m)
            # 在同一批实战改打上复核原始预测与校准预测的误差。
            if k!='m12':
                summary['raw_on_chosen'] = reliability(y,p[:,:,2],picked)
                # 仅衡量同一候选处的旧估值。旧策略可能更早出手，不能视为两策略轨迹重合。
                prior = p[:,:,3]
                summary['prior_on_chosen'] = reliability(y,prior,picked)
                add(k+'_chosen_mse_vs12',err**2-(prior-y)**2,picked)
                for name,m in [('above',picked&(prior>THRESHOLD)),
                               ('below',picked&(prior<=THRESHOLD))]:
                    summary['prior_'+name] = reliability(y,p[:,:,0],m)
                    add(k+'_prior_'+name+'_gain',y*m)
                    add(k+'_prior_'+name+'_bias',err,m)
            ci.update(ci_metrics(metrics,draws,SEED+j+1))
            np.testing.assert_allclose(sum(ci[k+'_'+name+'_gain']['mean'] for name in TYPES),
                                       y.mean(),atol=1e-9)
        details[k] = summary

    walls = len(mask)
    mean_gap = np.array([(net['pool']-net['pure'])[z].mean()
                         for z in np.array_split(np.arange(walls),4)])
    return dict(n=walls,seats=int(mask.size),draws=draws,totals=totals,details=details,ci=ci,
                pool_vs_pure_quarters=mean_gap.tolist(),
                m7=int(flags[:,:,0].sum()),m11=int(flags[:,:,1].sum()))


def wait(root,name,follow):
    since = time.monotonic()
    while not (root/name/'done.json').exists():
        require(follow and time.monotonic()-since<3600,'等待分片完成超时')
        time.sleep(4)


def evaluate(root,follow=False):
    torch.set_num_threads(1)
    models = load_models(root)
    signature = setup(root)
    for which in ARMS:
        name = which+'/probe'
        wait(root,name,follow)
        summary = probe(dataset(root,which,'probe'),models)
        dump(root/(which+'-probe.json'),dict(design=signature,freeze=sha(root/'freeze.json'),
             source=sha(root/name/'done.json'),summary=summary))
        print(name, {k:(round(v['bias'],2),round(v['rmse'],2))
                     for k,v in summary['groups']['first'].items()},flush=True)
    for k in BOARDS:
        wait(root,k,follow)
        t = time.monotonic()
        s = summarize(load_results(root,k))
        dump(root/(k+'-summary.json'),dict(design=signature,freeze=sha(root/'freeze.json'),
             source=sha(root/k/'done.json'),summary=s,seconds=time.monotonic()-t))
        print(k, s['ci']['pool_vs_pure'],s['ci']['pool_vs_m12'],s['ci']['pure_vs_m12'],flush=True)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    evaluate(args.root,args.follow)
