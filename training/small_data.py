"""M7 读盘与配对审计。全部分片先按墙和座位验证，测试分片须在选型锁定后消费。"""
import json
from pathlib import Path

import numpy as np

from ppo import sha
from small_collect import BOT, CHUNK, FEATURES, SPLITS, WIDTH, layout


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def read(path):
    return json.loads(Path(path).read_text())


def validate(data, start, n, test):
    seats = 4 if test else 1
    walls = np.arange(start, start+n)[:, None]
    expected = np.arange(4)[None, :] if test else (walls-1)//4 % 4
    ids, x, a, b, ref = (data[k] for k in ('ids','x','base','other','l2'))
    require(ids.shape == (n,seats,5) and x.shape == (n,seats,len(FEATURES))
            and a.shape == b.shape == (n,seats,3), "分片形状错误")
    require((ids[:,:,0] == walls).all() and (ids[:,:,1] == expected).all(), "墙号或座位错误")
    case = ids[:,:,3] >= 0
    require((ids[case,2] >= 0).all() and (ids[case,2] < 1024).all()
            and (ids[case,3:] < 24).all() and (ids[case,4] >= 0).all()
            and (ids[case,3] != ids[case,4]).all(), "分支版本或动作错误")
    require((ids[~case,2:] == [0,-1,-1]).all() and (x[~case] == 0).all()
            and (a[~case] == b[~case]).all(), "无干预座次发生变化")
    require((x[case,0] > 0).all() and (x[case,16] > 0).all() and (x[case,1] > 0).all()
            and (x[case,10] > 0).all()
            and np.isin(x[case,2], [0,1]).all() and (a[case,2] == 0).all(),
            "出现异常小和或输入")
    require((x[case,17] >= x[case,18]).all() and (x[case,21] >= x[case,22]).all()
            and (x[case,17] <= x[case,10]).all()
            and (x[case,21] <= 3*x[case,10]).all(), "未见和张错误")
    if test:
        require(ref.shape == a.shape and (ref[:,:,0].sum(1) == 0).all()
                and (ref[:,:,1].sum(1) <= 1).all(), "L2 同墙结算不守恒")
    else:
        require(not ref.size, "非评测分片混入基准")
    for result in (a,b,ref) if test else (a,b):
        require(np.isin(result[:,:,1:],[0,1]).all()
                and (result[:,:,1] >= result[:,:,2]).all(), "和牌/金顶计数错误")
    return int(case.sum())


def dataset(root, name, parent):
    layout()
    if name == 'test':
        lock = read(root/'freeze.json')
        require(lock['model'] == sha(root/'gate.pt') and lock['parent'] == sha(parent)
                and lock['design'] == sha(root/'design.json'), "评测前冻结校验失败")
    require(read(root/'design.json') == dict(schema=1, parent=sha(parent), features=FEATURES,
            bot=BOT, chunk=CHUNK, batch=WIDTH, splits={k:list(v) for k,v in SPLITS.items()}),
            "版本或牌墙方案变化")
    start, count = SPLITS[name]
    folder = root/name
    stats = read(folder/'done.json')
    arrays, hashes, cases, elapsed = [], {}, 0, 0.
    for i in range(0, count, CHUNK):
        path = folder/f'{i:05d}.npz'
        hashes[path.name] = sha(path)
        with np.load(path, allow_pickle=False) as f:
            data = {k:f[k] for k in ('ids','x','base','other','l2')}
            elapsed += float(f['seconds'])
        cases += validate(data, start+i, min(CHUNK,count-i), name == 'test')
        arrays.append(data)
    require(stats['cases'] == cases and stats['walls'] == count
            and abs(stats['seconds'] - elapsed) < 1e-5, "计数或时长不匹配")
    return {k:np.concatenate([a[k] for a in arrays]) for k in arrays[0]}, dict(
        **stats, sha256=hashes, start=start)
