"""冻结后的补充分析。分开观察估值变号、波动保护和完整实战中减少出手的影响。"""
import numpy as np
import torch

from bridge import dump
from general_fit import target
from ppo import sha
from reliable_eval import wait
from simple_eval import ci_metrics
from small_data import require
from trust_collect import ARMS, BOARDS, DRAW, PROBE, SPEC, dataset, parser, setup
from trust_eval import large_loss, names
from trust_play import CHOOSERS, POLICIES, results


def on_old(d):
    ids = d['ids']
    target_gain = target(d)
    stats = {}
    # 固定原版的首改局面，检验新系数如何改变对同一备选的判断。
    for j,k in enumerate(PROBE[:4]):
        m = (ids[:,9]&(1<<j))!=0
        cols = slice(4+3*j,7+3*j)
        require((d['pred'][m,j,0]>d['pred'][m,j,1]).all(),'原首改标记异常')
        stats[k] = dict(gain=target_gain[m],table=ids[m,10],small=ids[m,8],
                        orig=d['pred'][m,j,:],after=d['pred'][m,cols,:])
    summary = {}
    for name,members in [('main',PROBE[:3]),('stress',PROBE[3:4])]:
        pooled = {field:np.concatenate([stats[k][field] for k in members]) for field in stats[members[0]]}
        y = pooled['gain']
        table = pooled['table']
        out = {}
        for key,rows in dict(all=table>=0,standard=table==0,weak=table==1,
                             weak_small=(table==1)&(pooled['small']==1)).items():
            if not rows.any():
                continue
            group = dict(n=int(rows.sum()),actual=float(y[rows].mean()),
                         pred=float(pooled['orig'][rows,0].mean()),spread=float(pooled['orig'][rows,1].mean()))
            for j,a in enumerate(ARMS):
                p,u = pooled['after'][:,j,:].T
                g = dict(pred=float(p[rows].mean()),spread=float(u[rows].mean()))
                for label,mask in dict(negative=p<=0,protected=(p>0)&(p<=u*SPEC['penalty']),
                                       accept=p>u*SPEC['penalty']).items():
                    v = rows&mask
                    g[label] = dict(n=int(v.sum()),rate=float(v.sum()/rows.sum()),
                                    actual=float(y[v].mean()) if v.any() else None)
                require(sum(g[q]['n'] for q in ['negative','protected','accept'])==group['n'],
                        '门槛划分不全')
                group[a] = g
            out[key] = group
        summary[name] = out
    return summary


def transitions(d,draws=DRAW):
    n = len(d['walls'])
    def group(k):
        ix = [CHOOSERS.index(name) for name in names(k)]
        cols = [POLICIES.index(name) for name in names(k)]
        return d['changes'][:,:,ix,0]>=0,d['results'][:,:,cols,0].astype(float)/6.
    out,metrics = {},{}
    active,old = group('m15')
    for k in ARMS:
        after,new = group(k)
        diff = new-old
        parts = {}
        for label,m in dict(stopped=active&~after,added=~active&after,both=active&after,
                            neither=~active&~after).items():
            contribution = (diff*m).mean(2)
            parts[label] = dict(rate=float(m.mean()),n=int(m.sum()),gain=float(contribution.mean()),
                                conditional=float(diff[m].mean()) if m.any() else None)
            if label!='neither':
                metrics[k+'_'+label] = contribution.sum(1),np.full(n,4)
        require(parts['neither']['gain']==0,'均不出手时有差异')
        np.testing.assert_allclose(sum(g['gain'] for g in parts.values()),diff.mean(),atol=1e-9)
        out[k] = parts
    return dict(groups=out,ci=ci_metrics(metrics,draws,2026122420),n=n,draws=draws)


def conditional(d,draws=DRAW):
    """在各自实际改打的座次内另算大误差率，检验机会变化对主要指标的影响。"""
    metrics,diffs = {},{}
    for k in ['m15',*ARMS]:
        ix = [CHOOSERS.index(name) for name in names(k)]
        cols = [POLICIES.index(name) for name in names(k)]
        active = d['changes'][:,:,ix,0]>=0
        y = (d['results'][:,:,cols,0].astype(float)-d['results'][:,:,:1,0])/6.
        p = d['pred'][:,:,ix,0]
        count = (active&large_loss(p,y)).sum((1,2))
        metrics[k] = count,active.sum((1,2))
        if k!='m15':
            diffs[k+'_vs_m15'] = k,'m15'
    return ci_metrics(metrics,draws,2026122421,ratio_diffs=diffs)


def run(root,follow):
    torch.set_num_threads(1)
    meta = dict(design=setup(root),freeze=sha(root/'freeze.json'),eval=sha(root/'evaluation.json'),
                probe=sha(root/'probe/done.json'),supplement=True)
    fixed = on_old(dataset(root,'probe'))
    dump(root/'fixed.json',dict(**meta,summary=fixed))
    print('fixed',fixed['main']['all'],flush=True)
    for key in BOARDS:
        wait(root,key,follow)
        data = results(root,key)
        s = transitions(data)
        s['conditional'] = conditional(data)
        dump(root/(key+'-shifts.json'),dict(**meta,source=sha(root/key/'done.json'),summary=s))
        print(key,'ok',flush=True)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    run(args.root,args.follow)
