"""独立复算 M11 与 M10 的整墙净分差，检查稀疏分歧对结论的影响。"""
import numpy as np

from bridge import dump
from ppo import sha
from simple_walls import WALLS,parser,read,require,setup


def recompute(gaps,reps=1000000):
    # 每面墙一个原始总分差，非零墙各有一票，其他墙合并为一个零值类别。
    n=len(gaps)
    nonzero=gaps[gaps!=0]
    p=np.full(len(nonzero)+1,1/n)
    p[-1]=(n-len(nonzero))/n
    rng=np.random.default_rng(11301987)
    draws=np.empty(reps)
    for i in range(0,reps,8192):
        size=min(8192,reps-i)
        times=rng.multinomial(n,p,size=size)
        draws[i:i+size]=(times[:,:-1]@nonzero)/(4*n)
    lo,lower,hi=np.quantile(draws,[.025,.05,.975])
    return dict(n=n,changed_score=len(nonzero),draws=reps,lower95=float(lower),
                ci95=[float(lo),float(hi)],se=float(gaps.std(ddof=1)/(4*np.sqrt(n))),
                mean=float(gaps.mean()/4),min_wall=float(gaps.min()),max_wall=float(gaps.max()),
                omit_best=float((gaps.sum()-gaps.max())/((n-1)*4)),
                omit_worst=float((gaps.sum()-gaps.min())/((n-1)*4)))


def run(args):
    root=args.root
    setup(args)
    s=read(root/'summary.json')
    path=root/'predictions.npz'
    require(s['predictions']==sha(path) and s['rule']==sha(root/'rule.json'),"预测文件变化")
    with np.load(path) as z:
        orig=(z['m11'][...,0]-z['m10'][...,0])/6.
        require(orig.shape==(WALLS,4) and (orig!=0).sum()==s['summary']['counts']['nonzero'],
                "座次或差异记录不一致")
        row_sum=orig.sum(1)
    r=recompute(row_sum)
    np.testing.assert_allclose(s['summary']['ci']['m11_m10']['mean'],r['mean'])
    dump(root/'precision.json',dict(rule=s['rule'],predictions=s['predictions'],**r))
    print(r)


if __name__=='__main__':
    run(parser().parse_args())
