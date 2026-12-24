"""四种在线策略从发牌起运行，核对离线按分支取值的正确性。"""
from concurrent.futures import ThreadPoolExecutor
import time

import numpy as np
import torch

from bridge import dump
from lai_collect import BatchPolicy,parser,play,WIDTH
from lai_data import dataset
from lai_eval import estimate,four
from lai_fit import load_lai
from model import load
from small_data import require,read
from small_fit import load_gate


def original(obs,k,g,extra):
    # 两动作相同分数时 A 的 argmax 取顺序在先的动作。
    return bool(extra[-1]>0 or (extra[-1]==0 and k<g))


def verify(a,m7,m8,d,pred,workers):
    chosen = four(d,pred)
    ids = d['ids']
    mask = (ids[:,:,2]>=0) & ((ids[:,:,5]==1)!=(pred>0))
    touched = (chosen['m7'][:,:,-1]>=0)|(chosen['both'][:,:,-1]>=0)
    modes = [('a',None,original),('m7',m7,original),('m8',None,m8),('both',m7,m8)]
    n = min(len(ids),WIDTH)
    for key,seven,policy in modes:
        for seat in range(4):
            observed = play(a,seven,int(ids[0,0,0]),np.full(n,seat),workers,policy)
            np.testing.assert_array_equal(observed,chosen[key][:n,seat])
    # 复跑每个改打座次。没有 M7 先过或后过的座次，两组 M7 开关选择必然相同。
    def check(pos):
        i,s = pos
        wall = int(ids[i,s,0])
        diffs = []
        for key,seven,policy in modes:
            if not touched[i,s] and key in ('a','m8'):
                continue
            expected = chosen[key][i,s]
            raw = play(a,seven,wall,np.array([s]),1,policy)[0]
            if not np.array_equal(raw,expected):
                diffs.append(dict(wall=wall,seat=int(s),policy=key,scalar=raw.tolist(),
                                  collected=expected.tolist()))
            observed = play(BatchPolicy(a),seven,wall,np.array([s]),1,policy)[0]
            if not np.array_equal(observed,expected):
                raise ValueError(f"批量实打与离线不一致 {wall} {s} {key} {observed} {expected}")
        return diffs
    with ThreadPoolExecutor(max_workers=workers) as pool:
        diffs = [row for rows in pool.map(check,zip(*np.where(mask))) for row in rows]
    return dict(prefix_each=n*4,changed=int(mask.sum()),overlap=int((touched&mask).sum()),
                scalar_differences=diffs, scalar_seats=len({(d['wall'],d['seat']) for d in diffs}))


def run(root,parent,seven,workers):
    torch.set_num_threads(1)
    t = time.monotonic()
    a,_ = load(parent)
    m7 = load_gate(seven,parent)
    m8 = load_lai(root,parent,seven)
    d,stats = dataset(root,'test',parent,seven,a)
    summary = read(root/'summary.json')
    require(stats==summary['test'] and read(root/'freeze.json')['gate']==summary['gate'],
            "评测记录不匹配")
    pred = estimate(d,m8)
    with np.load(root/'predictions.npz') as z:
        np.testing.assert_array_equal(z['delta'],pred)
        np.testing.assert_array_equal(z['ids'],d['ids'])
        for k,v in four(d,pred).items():
            np.testing.assert_array_equal(z[k],v)
    result = verify(a,m7,m8,d,pred,workers)
    require(result['changed']==summary['counts']['joint_changed']
            and result['overlap']==summary['counts']['overlap'],"改打数不一致")
    result.update(gate=summary['gate'],seconds=time.monotonic()-t)
    dump(root/'verification.json',result)
    print(result)


if __name__=='__main__':
    p = parser()
    p.add_argument('--workers',type=int,default=6)
    args = p.parse_args()
    run(args.root,args.parent,args.seven,args.workers)
