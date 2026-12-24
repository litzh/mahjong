"""结果后补查 152 号仅最新模型的反向杠补异常。只读冻结版本，不用于重训或选模。"""
import numpy as np
import torch

from bridge import dump, native
from general_verify import single as baseline
from ppo import sha
from replay_collect import BOT, SEEDS, codes, dataset, parser
from replay_play import CHOOSERS, POLICIES, results, tools_for
from replay_verify import predict_one
from small_data import require
from style_verify import single


def breakdown(d,name):
    j = CHOOSERS.index(name)
    _,old,new,_ = np.moveaxis(d['changes'][:,:,j],2,0)
    code = 10*old+new
    p = d['pred'][:,:,j,0]
    y = (d['results'][:,:,POLICIES.index(name),0]-d['results'][:,:,0,0])/6.
    stats = {}
    for move in np.unique(code[old>=0]):
        m = code==move
        stats[str(move)] = dict(n=int(m.sum()),rate=float(m.mean()),pred=float(p[m].mean()),
                                actual=float(y[m].mean()),gain=float(y[m].sum()/y.size))
    np.testing.assert_allclose(sum(v['gain'] for v in stats.values()),y.mean(),atol=1e-9)
    return code,stats


def run(root,workers):
    torch.set_num_threads(1)
    tools = tools_for(root)
    d = results(root,'test')
    focus = 'latest152'
    out = dict(source=sha(root/'test/done.json'),eval=sha(root/'evaluation.json'),
               focus=focus,posthoc=True,stats={},cal={})
    for name in CHOOSERS:
        _,out['stats'][name] = breakdown(d,name)
    # 每轮三组使用同一校准集，另查反向杠补是否进入校准。
    for seed in SEEDS:
        cal = dataset(root,f'{seed}/cal')
        with np.load(root/str(seed)/'experience.npz',allow_pickle=False) as pool:
            selected = pool['cal_ids']
        index = {tuple(r):j for j,r in enumerate(cal['ids'])}
        rows = [index[tuple(r)] for r in selected]
        count = int((codes(cal['obs'][rows],selected)==2).sum())
        out['cal'][str(seed)] = count
    code,_ = breakdown(d,focus)
    ii,ss = np.where(code==2)
    require(len(ii)>0,'没有普通舍牌转单张杠补')
    tiles,steps = [],[]
    for offset in range(0,len(ii),128):
        idx,seats = ii[offset:offset+128],ss[offset:offset+128]
        roots = [(int(d['walls'][r]),int(s)) for r,s in zip(idx,seats,strict=True)]
        def log(t,step,a,b,p,u):
            require(a[0] and b[2] and bool(b[16])!=bool(b[17]),'改打牌种不符')
            tiles.append('lai' if b[17] else 'pi')
            steps.append(step)
            np.testing.assert_allclose([p,u],d['pred'][idx[t],seats[t],CHOOSERS.index(focus),:2],
                                       atol=.002,rtol=1.e-4)
        env = native.Batch.focal(roots,workers,BOT)
        y,c = single(env,tools,seats,focus,predict=predict_one,on_change=log)
        np.testing.assert_array_equal(c,d['changes'][idx,seats,CHOOSERS.index(focus)])
        np.testing.assert_array_equal(y,d['results'][idx,seats,POLICIES.index(focus)])
        ref = baseline(tools,native.Batch.focal(roots,workers,BOT),roots,'a')
        np.testing.assert_array_equal(ref,d['results'][idx,seats,0])
        if offset%1024==0:
            print(len(tiles),len(ii),flush=True)
    require(len(tiles)==len(ii),'重打记录不完整')
    out.update(checked=len(ii),lai=tiles.count('lai'),pi=tiles.count('pi'),
               steps=np.bincount(steps).tolist())
    dump(root/'audit.json',out)
    print(len(ii),out['lai'],out['pi'],out['cal'])


if __name__=='__main__':
    args = parser().parse_args()
    run(args.root,args.workers)
