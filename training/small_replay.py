"""将 M3 过小和复核记录逐一放回原始牌墙，不参与 M7 拟合或选型。"""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys

import numpy as np

from bridge import dump, native


def recover(path, output):
    data = json.loads(path.read_text())
    if (data['config']['wall_start'] - 1) % 4:
        raise ValueError('这份 M3 归档的轮庄起点与训练环境不同')
    group = data['groups']['pass_hu']
    rows = group['rows']
    if len(set(r['wall'] for r in rows)) != len(rows):
        raise ValueError('原墙重复')
    def run(row):
        result = json.loads(native.replay_small(json.dumps(row), data['config']['bot_seed']))
        result['uniform'] = row['mean_delta']
        result['real'] = (result['other']['net6']-result['base']['net6'])/6.
        return result
    with ThreadPoolExecutor(max_workers=3) as pool:
        results = list(pool.map(run, rows))
    x = np.array([[r['uniform'], r['real'], r['real']-r['uniform'],
                   r['other']['hu'], r['other']['gold']] for r in results])
    np.testing.assert_allclose(x[:, 0].mean(), group['mean_delta'])
    rng = np.random.default_rng(2026122407)
    samples = np.vstack([x[rng.integers(len(x), size=(500,len(x)))].mean(1) for _ in range(40)])
    summary = {name:dict(mean=float(x[:,i].mean()),
                         ci95=np.quantile(samples[:,i],[.025,.975]).tolist())
               for i,name in enumerate(('uniform','real','change','hu','gold'))}
    attack = group['candidate']['attack']
    summary.update(original_hu=attack['hu']['rate'],original_gold=attack['jin_ding']['rate'],
                   cases=len(rows))
    dump(output,dict(summary=summary, rows=results))
    print(len(x),summary)


if __name__ == '__main__':
    recover(Path(sys.argv[1]), Path(sys.argv[2]))
