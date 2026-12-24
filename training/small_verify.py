"""复核每个发生干预的座次。从发牌开始直接运行冻结策略，以单桌推理交叉检查。"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys
import time

import numpy as np
import torch

from bridge import dump
from model import load
from small_collect import play
from small_data import dataset, read, require
from small_eval import predict, select
from small_fit import load_gate


def run(root,parent):
    torch.set_num_threads(1)
    start = time.monotonic()
    gate = load_gate(root,parent)
    model,_ = load(parent)
    data,stats = dataset(root,'test',parent)
    summary = read(root/'summary.json')
    require(stats == summary['test'] and summary['model'] == read(root/'freeze.json')['model'],
            "评测记录或测试分片变化")
    delta,_,_ = predict(data,gate)
    take = delta>0
    chosen = select(data,take)
    with np.load(root/'predictions.npz') as z:
        np.testing.assert_array_equal(z['selected'],chosen)
        np.testing.assert_array_equal(z['pass_once'],take)
    def one(pos):
        i,s = pos
        wall = int(data['ids'][i,s,0])
        direct = play(model,wall,np.array([s]),1,policy=gate)[0]
        np.testing.assert_array_equal(direct[:5],data['ids'][i,s])
        np.testing.assert_array_equal(direct[5:-6],data['x'][i,s])
        np.testing.assert_array_equal(direct[-3:],chosen[i,s])
    with ThreadPoolExecutor(max_workers=5) as pool:
        list(pool.map(one,zip(*np.where(take))))
    # 按实际结果分账，各行只描述已发生的结果，不可用作决策前的分组。
    gold = chosen[:,:,2] > 0
    hu = chosen[:,:,1] > 0
    gain = (chosen[:,:,0]-data['base'][:,:,0])/6.
    groups = {}
    for key,mask in [('gold',gold),('other_hu',hu&~gold),('no_hu',~hu)]:
        groups[key] = dict(count=int((mask&take).sum()),net=float(gain[mask&take].sum()))
    np.testing.assert_allclose(sum(v['net'] for v in groups.values())/take.size,
                               summary['ci']['m7_a']['mean'])
    result = dict(model=summary['model'],verified=int(take.sum()),groups=groups,seconds=time.monotonic()-start)
    dump(root/'verification.json',result)
    print(result)


if __name__ == '__main__':
    run(Path(sys.argv[1]),Path(sys.argv[2]))
