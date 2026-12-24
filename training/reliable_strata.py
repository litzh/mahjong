"""冻结后探索性复核。按对手拆开可和决策，并检查训练与实战改打的覆盖差异。"""
import numpy as np
import torch

from bridge import dump
from general_collect import actions
from general_fit import target
from ppo import sha
from reliable_collect import ARMS, THRESHOLD, dataset, parser, setup
from reliable_eval import CORE, DRAWS, SEED
from reliable_fit import SPEC, inputs, load_models
from reliable_play import BOARDS, CHOOSERS, POLICIES, load_results
from simple_eval import ci_metrics


def compare(wall,y,pred,take,draws=DRAWS):
    walls,ix = np.unique(wall,return_inverse=True)
    def total(v):
        return np.bincount(ix,weights=v,minlength=len(walls))
    n = total(np.ones(len(y)))
    metrics = dict(actual=(total(y),n))
    results = {}
    for k,p in pred.items():
        m = take[k]
        metrics[k+'_bias'] = total(p-y),n
        metrics[k+'_chosen'] = total(y*m),total(m)
        results[k] = dict(pred=float(np.mean(p)),rmse=float(np.sqrt(np.mean((p-y)**2))),
                          chosen=int(m.sum()))
    loss = (pred['pool']-y)**2-(pred['pure']-y)**2
    metrics['pool_vs_pure_mse'] = total(loss),n
    return dict(n=len(y),walls=len(walls),models=results,ci=ci_metrics(metrics,draws,SEED))


def distribution(root):
    """比较单张杠补改为普通舍牌和改为不补两种选择。两类均可能换牌。"""
    record = {}
    for arm in ARMS:
        d = dataset(root,arm,'train')
        ids = d['ids']
        act = actions(d['obs'])
        old,new = act[np.arange(len(ids))[:,None],ids[:,4:6],:10].argmax(2).T
        record[arm] = dict(n=len(ids),to_discard=int(((old==2)&(new==0)).sum()),
                           no_draw=int(((old==2)&(new==1)).sum()))
    for board in BOARDS:
        d = load_results(root,board)
        y = d['results'][:,:,:,0]/6.
        stats = {}
        metrics = {}
        parts = {}
        for name in CORE:
            j = CHOOSERS.index(name)
            kind,old,new,_ = np.moveaxis(d['changes'][:,:,j],2,0)
            pred = d['pred'][:,:,j,0]
            gain = y[:,:,POLICIES.index(name)]-y[:,:,POLICIES.index('a')]
            small = d['changes'][:,:,j,3]==1
            parts[name] = dict(small=gain*small,rest=gain*~small)
            stats[name] = dict(picked=int((kind>=0).sum()))
            for label,k in [('to_discard',0),('no_draw',1)]:
                m = (old==2)&(new==k)
                stats[name][label] = dict(n=int(m.sum()),pred=float(pred[m].mean()) if m.any() else None)
                prefix = name+'_'+label
                metrics[prefix] = (gain*m).sum(1),m.sum(1)
                metrics[prefix+'_bias'] = ((pred-gain)*m).sum(1),m.sum(1)
                metrics[prefix+'_gain'] = (gain*m).sum(1),np.full(len(y),4)
        # 两组各自相对 A 的贡献相减，合计为完整配对差，无法等同于只改小和的收益。
        for k in ('small','rest'):
            diff = parts['pool'][k]-parts['pure'][k]
            metrics['pool_vs_pure_'+k] = diff.sum(1),np.full(len(y),4)
        record[board] = dict(source=sha(root/board/'done.json'),counts=stats,
                            ci=ci_metrics(metrics,DRAWS,SEED))
    return record


def run(root):
    torch.set_num_threads(1)
    models = load_models(root)
    record = dict(design=setup(root),freeze=sha(root/'freeze.json'),draws=DRAWS)
    for which in ARMS:
        d = dataset(root,which,'probe')
        x,y,ids = inputs(d),target(d),d['ids']
        pred = dict(m12=d['prior'].astype(float))
        take = dict(m12=pred['m12']>THRESHOLD)
        for k,model in zip(ARMS,models,strict=True):
            _,p,u = model.predict(x)
            pred[k] = p
            take[k] = p>SPEC['penalty']*u
        rows = {}
        for i,kind in enumerate(('l2','weak','mixed','a')):
            table = ids[:,10]==i
            if not table.any():
                continue
            rows[kind] = {}
            for sub,condition in [('hu',ids[:,3]==3),('small',ids[:,8]==1)]:
                use = table&condition
                if not use.any():
                    continue
                rows[kind][sub] = compare(ids[use,0],y[use],{k:v[use] for k,v in pred.items()},
                                         {k:v[use] for k,v in take.items()})
        record[which] = dict(source=sha(root/which/'probe/done.json'),tables=rows)
    record['distribution'] = distribution(root)
    dump(root/'strata.json',record)


if __name__=='__main__':
    run(parser().parse_args().root)
