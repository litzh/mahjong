"""M7 一次过小和。每个可干预座次在决策前分叉，其他座次只走 A 路径。"""
import argparse
import json
from pathlib import Path
import time

import numpy as np
import torch

from bridge import INPUT, native, dump
from model import load
from ppo import sha

FEATURES = """now wall draw hard fan dealer opened lai unseen_lai unseen_pi unseen
max_open sum_open max_fan sum_fan closed gold_value
self_live self_gold self_big self_sum claim_live claim_gold claim_big claim_sum""".split()

# 按墙切分。训练/开发每墙一座，独立测试每墙四座，另跑一次原始四家 L2。
SPLITS = dict(smoke=(80000001, 512), train=(81000001, 49152), dev=(82000001, 8192),
              test=(83000001, 8192))
BOT = 84000001
WIDTH = 128
CHUNK = 1024


def layout():
    for key, (start, n) in SPLITS.items():
        if start <= 75000512 or n % WIDTH or any(
                start < t+k and t < start+n for j, (t, k) in SPLITS.items() if j != key):
            raise ValueError("牌墙划分错误")


def outcome(result, seat):
    scores, winner, gold = result
    if sum(scores) or (winner < 0 and gold):
        raise ValueError("终局错误")
    return scores[seat], int(winner == seat), int(winner == seat and gold)


@torch.inference_mode()
def play(model, start, seats, workers, policy=None):
    """policy=None 生成完整对照。传入策略时只实际走策略选择，且不会调用 immediate。"""
    roles = np.full((len(seats), 4), 2, np.uint8)
    roles[np.arange(len(seats)), seats] = 0
    env = native.Batch(start, len(seats), workers, model.aux, roles.tolist(), BOT)
    buf, actors, _ = env.frame()
    samples = {}
    while actors:
        x = np.frombuffer(buf, np.uint8).reshape(-1, INPUT).copy()
        logits, _ = model(torch.from_numpy(x))
        picks = logits.argmax(1).numpy()
        acts = x[:, 768:].reshape(-1, 24, 48)
        for row in np.flatnonzero(acts[np.arange(len(picks)), picks, 8]):
            table, seat, count = actors[row]
            if table in samples:
                continue
            opt = env.small_option(table)
            if opt is None:
                continue
            rev, alt, facts = opt
            if seat != seats[table] or not 0 <= alt < count or len(facts) != len(FEATURES):
                raise ValueError("分支请求异常")
            if not acts[row, alt, 0 if facts[2] else 9]:
                raise ValueError("替代动作应为自摸舍牌或响应过")
            if policy is None:
                baseline = outcome(env.immediate(table), seat)
                take = True
            else:
                baseline = None
                take = policy(facts)
            samples[table] = (rev, picks[row], alt, facts, baseline)
            if take:
                picks[row] = alt
        buf, actors, _ = env.step(picks.tolist())

    rows = []
    for i, result in enumerate(env.results()):
        end = outcome(result, seats[i])
        rev, hu, alt, facts, base = samples.get(i, (0, -1, -1, [0]*len(FEATURES), None))
        rows.append([start+i, seats[i], rev, hu, alt, *facts, *(base or end), *end])
    return np.array(rows, dtype=np.int64)


def l2(start, n, workers):
    env = native.Batch(start, n, workers, False, [[2]*4 for _ in range(n)], BOT)
    return np.array([[outcome(r, s) for s in range(4)] for r in env.results()], dtype=np.int64)


def block(model, split, start, n, workers):
    parts, reference = [], []
    for offset in range(0, n, WIDTH):
        wall = start+offset
        if split == 'test':
            seats = [np.full(WIDTH, seat) for seat in range(4)]
            reference.append(l2(wall, WIDTH, workers))
        else:
            seats = [((wall-1+np.arange(WIDTH))//4) % 4]
        parts.append(np.stack([play(model, wall, s, workers) for s in seats], axis=1))
    data = np.concatenate(parts, axis=0)
    return dict(ids=data[:, :, :5], x=data[:, :, 5:-6], base=data[:, :, -6:-3],
                other=data[:, :, -3:], l2=np.concatenate(reference) if reference else np.empty(0))


def run(root, parent, splits, workers):
    layout()
    torch.set_num_threads(1)
    model, _ = load(parent)
    plan = dict(splits={k:list(v) for k,v in SPLITS.items()}, schema=1, parent=sha(parent),
                features=FEATURES, bot=BOT, chunk=CHUNK, batch=WIDTH)
    root.mkdir(parents=True, exist_ok=True)
    path = root/'design.json'
    if path.exists():
        if json.loads(path.read_text()) != plan:
            raise ValueError("已有采集方案不匹配")
    else:
        dump(path, plan)
    for split in splits:
        folder = root/split
        folder.mkdir(exist_ok=True)
        start, count = SPLITS[split]
        total = 0.
        cases = 0
        for offset in range(0, count, CHUNK):
            path = folder/f'{offset:05d}.npz'
            n = min(CHUNK, count-offset)
            if not path.exists():
                t = time.monotonic()
                data = block(model, split, start+offset, n, workers)
                temp = path.with_suffix('.part')
                with temp.open('wb') as f:
                    np.savez_compressed(f, **data, seconds=time.monotonic()-t)
                temp.replace(path)
            with np.load(path) as data:
                total += float(data['seconds'])
                cases += int((data['ids'][:,:,3] >= 0).sum())
            status = 'sealed' if split == 'test' else f'{cases} cases'
            print(f'{split} {offset+n}/{count} walls {status} {total:.1f}s '
                  f'{(offset+n)/total:.1f} walls/s', flush=True)
        dump(folder/'done.json', dict(walls=count, cases=cases, seconds=total, workers=workers))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("parent", type=Path)
    p.add_argument("splits", nargs="+", choices=SPLITS)
    p.add_argument("--workers", type=int, default=9)
    a = p.parse_args()
    run(a.root, a.parent, a.splits, a.workers)
