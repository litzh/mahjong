"""固定最终权重，换座比较 A、PPO 及 L2，另测一家 PPO 对三家 A。"""
import argparse
from collections import Counter
import json
from pathlib import Path
import time

import numpy as np
import torch

from bridge import ACTION, INPUT, MAX_ACTIONS, STATE, dump, native
from evaluate import check_walls, play_arena
from model import POINT_SCALE, load
from ppo import sha

# 主评测和三个辅助评测各用一段新墙，全部从 A 庄开始。
ARENAS = {
    "l2": (31000001, 1024, [2, 2, 2]),
    "mixed": (32000001, 512, [1, 2, 3]),
    "weak": (35000001, 512, [1, 1, 1]),
}
BOT = 33000001
DIRECT = 34000001


def paired(deltas):
    """与 Rust 相同的区间端点，按整面墙重抽，使用独立的固定随机流。"""
    samples = np.asarray(deltas, dtype=np.float64)
    n = len(samples)
    if n < 2 or not np.isfinite(samples).all():
        raise ValueError("配对样本无效")
    rng = np.random.default_rng(BOT)
    means = np.sort(rng.choice(samples, (2000, n)).mean(1))
    return dict(samples=n, mean_delta=float(samples.mean()), ci95=means[[49, 1949]].tolist(),
                resamples=2000, unit="wall_seed")


def stats(arm):
    return dict(net=arm["mean_net"], hu=arm["attack"]["hu"]["rate"],
                gold=arm["attack"]["jin_ding"]["rate"],
                live=arm["progress"]["first_live_wait"]["reached"]["rate"],
                dealt_in=arm["defense"]["dian_pao"]["rate"])


def compare(a, b):
    def config(r):
        return {k: v for k, v in r["config"].items() if k != "candidate"}

    if config(a) != config(b) or a["versions"] != b["versions"]:
        raise ValueError("除模型外的评测配置或版本不同")
    changes = []
    for x, y in zip(a["seeds"], b["seeds"], strict=True):
        if x["wall_seed"] != y["wall_seed"] or x["dealer"] != y["dealer"]:
            raise ValueError("牌墙或庄位不同")
        if [p["target"] for p in x["pairs"]] != list("ABCD"):
            raise ValueError("轮座不完整")
        for u, v in zip(x["pairs"], y["pairs"], strict=True):
            if u["target"] != v["target"] or u["baseline"] != v["baseline"]:
                raise ValueError("基准结果或替换座位不同")
        changes.append(y["mean_delta"]-x["mean_delta"])
    sa, sb = a["summary"], b["summary"]
    return dict(a=stats(sa["candidate"]), b=stats(sb["candidate"]), l2=stats(sa["baseline"]),
                a_l2=sa["paired"], b_l2=sb["paired"], b_a=paired(changes),
                timing=dict(a=a["timing"]["candidate"], b=b["timing"]["candidate"],
                            l2=b["timing"]["baseline"]),
                games=sa["games"]+sb["games"], seconds=a["seconds"]+b["seconds"])


def diagnose(x, pa, pb, counts):
    """只在四家 A 实际走到的局面上对照。留牌统计第一步普通舍牌，不要求后续持续保留。"""
    act = x[:, STATE:].reshape(-1, MAX_ACTIONS, ACTION)
    hu = act[:, :, 8] > 0
    normal = (act[:, :, 0] > 0) & (act[:, :, 16:18].sum(2) == 0)
    pi = (x[:, :34]*(x[:, 68:102] > 0)).sum(1)
    lai = (x[:, :34]*(x[:, 102:136] > 0)).sum(1)
    eligible = normal.any(1) & ~hu.any(1)
    counts["decisions"] += len(x)
    counts["changed"] += int((pa != pb).sum())
    for key, mask, choice in (
        ("skip_hu", hu.any(1), ~hu),
        ("keep_pi", eligible & (pi == 1) & (lai > 0) & ((act[:, :, 2] * act[:, :, 16]) > 0).any(1), normal),
        ("keep_lai", eligible & (lai >= 2) & ((act[:, :, 2] * act[:, :, 17]) > 0).any(1), normal),
    ):
        counts[key] += int(mask.sum())
        for label, picks in (("a", pa), ("b", pb)):
            counts[label+"_"+key] += int(choice[np.arange(len(x)), picks][mask].sum())


@torch.inference_mode()
def direct(a, b, start, walls, workers, probe=None):
    t = time.monotonic()
    counts = Counter()
    probe_counts = Counter()
    squared = np.zeros(3)
    records = []
    for base in range(0, walls, 128):
        n = min(128, walls-base)
        candidate = np.empty((n, 4), dtype=np.int64)
        forecasts = []
        for seat in [-1, 0, 1, 2, 3]:
            env = native.Batch(start+base, n, workers, a.aux)
            buf, actors, results = env.frame()
            while actors:
                x = np.frombuffer(buf, np.uint8).reshape(-1, INPUT).copy()
                rows = torch.from_numpy(x)
                la, va = a(rows)
                lb, vb = b(rows)
                if not (torch.isfinite(la).all() and torch.isfinite(lb).all()):
                    raise ValueError("直接对战 logits 非有限值")
                pa, pb = la.argmax(1).numpy(), lb.argmax(1).numpy()
                ids = np.asarray(actors)
                if seat == -1:
                    diagnose(x, pa, pb, counts)
                    if probe is not None:
                        probe_logits, _ = probe(rows)
                        if not torch.isfinite(probe_logits).all():
                            raise ValueError("旁测模型 logits 非有限值")
                        diagnose(x, pa, probe_logits.argmax(1).numpy(), probe_counts)
                    forecasts.append((ids, va.numpy(), vb.numpy()))
                picks = np.where(ids[:, 1] == seat, pb, pa)
                buf, actors, results = env.step(picks.tolist())
            if len(results) != n or any(r is None or sum(r) for r in results):
                raise ValueError("直接对战未结束或分数不守恒")
            if seat == -1:
                baseline = np.asarray(results)
                # 同一批由 A 续打的局面，按非强制决策加权。只作样本外预测诊断。
                for ids, va, vb in forecasts:
                    actual = baseline[ids[:, 0], ids[:, 1]]/6.
                    estimates = np.stack((np.zeros_like(actual), va, vb))*POINT_SCALE
                    squared += np.square(estimates-actual).sum(1)
            else:
                candidate[:, seat] = np.asarray(results)[:, seat]
        for i in range(n):
            records.append(dict(wall=start+base+i, a_sixths=baseline[i].tolist(),
                                b_sixths=candidate[i].tolist(),
                                mean_delta=float((candidate[i]-baseline[i]).mean()/6)))
    rmse = np.sqrt(squared/counts["decisions"])
    result = dict(start=start, games=walls*5, b_a=paired([r["mean_delta"] for r in records]),
                  rmse=dict(zip(("zero", "a", "b"), rmse.tolist())),
                  choices=dict(counts), seconds=time.monotonic()-t, records=records)
    if probe is not None:
        result["probe"] = dict(probe_counts)
    return result


def verify(report, start, walls, opponents, digest, workers):
    cfg, summary = report["config"], report["summary"]
    q = summary["quality"]
    if (report["status"] != "ok" or cfg["candidate"]["checkpoint"] != digest
            or cfg["workers"] != workers or cfg["bot_seed"] != str(BOT)
            or cfg["baseline"]["level"] != 2 or [x["level"] for x in cfg["opponents"]] != opponents
            or [int(r["wall_seed"]) for r in report["seeds"]] != list(range(start, start+walls))
            or summary["games"] != q["verified_replays"] or summary["games"] != 8*walls
            or any(q[k] for k in ("failed_seeds", "fallbacks", "illegal_actions", "replay_mismatches", "unfinished"))):
        raise ValueError("评测配置不一致或完整性检查未通过")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("parent", type=Path)
    p.add_argument("root", type=Path)
    p.add_argument("--workers", type=int, default=8)
    p.add_argument("--smoke", action="store_true", help="每组只测 4 面墙，单独输出")
    args = p.parse_args()
    torch.set_num_threads(1)
    out = args.root/("evaluation-smoke" if args.smoke else "evaluation")
    out.mkdir(exist_ok=True)
    a, am = load(args.parent)
    b, bm = load(args.root/"model.pt")
    digests = dict(a=sha(args.parent), b=sha(args.root/"model.pt"))
    if (digests["a"] != bm["ppo"]["parent_sha256"] or bm["trained_hands"] != bm["ppo"]["hands"]
            or am["data"] != bm["data"] or not (a.aux and b.aux)):
        p.error("需要同源的模型 A 和完整的自博弈最终权重")
    output = dict(checkpoints=digests, trained_hands=bm["trained_hands"], workers=args.workers)
    shift = 100000 if args.smoke else 0
    for name, (start, walls, opponents) in ARENAS.items():
        start += shift
        walls = 4 if args.smoke else walls
        reports = []
        for label, net, meta in [("a", a, am), ("b", b, bm)]:
            path = out/f"{name}-{label}.json"
            check_walls(bm, start, walls)
            if path.exists():
                r = json.loads(path.read_text())
            else:
                r = play_arena(net, meta, digests[label], start, walls, BOT, args.workers, opponents)
            verify(r, start, walls, opponents, digests[label], args.workers)
            if not path.exists():
                dump(path, r)
            reports.append(r)
            print(name, label, "seconds", r["seconds"], "net - L2", r["summary"]["paired"]["mean_delta"])
        output[name] = compare(*reports)
        print(name, "B-A", output[name]["b_a"])
    n = 4 if args.smoke else 1024
    check_walls(bm, DIRECT+shift, n)
    d = direct(a, b, DIRECT+shift, n, args.workers)
    dump(out/"direct.json", dict(checkpoints=digests, **d))
    d.pop("records")
    print("direct", d)
    output["direct"] = d
    dump(out/"summary.json", output)


if __name__ == "__main__":
    main()
