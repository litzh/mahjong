"""M3 原始留癞样本的独立复核，不读 M8 训练、选型或保留集。"""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys

import numpy as np

from bridge import dump,native
from small_data import read,require
from small_eval import intervals


def recover(source,dest):
    data = read(source)
    cfg = data['config']
    group = data['groups']['keep_lai']
    rows = group['rows']
    require((cfg['wall_start']-1)%4==0 and len({r['wall'] for r in rows})==len(rows),
            "M3 轮庄或墙号不匹配")
    def job(row):
        r = json.loads(native.replay_lai(json.dumps(row),cfg['bot_seed']))
        r['uniform'] = row['mean_delta']
        return r
    with ThreadPoolExecutor(max_workers=3) as pool:
        results = list(pool.map(job,rows))
    amounts = {}
    rates = {}
    for key in ('base','other','protected'):
        amounts[key] = np.array([r[key]['net6']/6. for r in results])
        rates[key] = {k:float(np.mean([r[key][k] for r in results])) for k in ('hu','gold')}
    uniform = np.array([r['uniform'] for r in results])
    np.testing.assert_allclose(uniform.mean(),group['mean_delta'])
    once = amounts['other']-amounts['base']
    held = amounts['protected']-amounts['base']
    metrics = dict(uniform=uniform,once=once,held=held,additional=held-once,shift=held-uniform)
    ci = intervals({k:(v,np.ones(len(rows))) for k,v in metrics.items()})
    dump(dest,dict(cases=len(rows),ci=ci,rates=rates,rows=results))
    print(len(rows),ci,rates)


if __name__=='__main__':
    recover(Path(sys.argv[1]),Path(sys.argv[2]))
