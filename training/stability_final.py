"""M6 开发集锁定后统一做留出评测。每次作差都保留完整牌墙和训练配对。"""
import argparse
from concurrent.futures import ProcessPoolExecutor
from itertools import permutations
import multiprocessing
from pathlib import Path
import time

import numpy as np
import torch

from audit_ppo import audit
from bridge import INPUT, dump, native
from compare_ppo import BOT, compare, stats, verify
from compare_pool import arena_report
from model import load
from ppo import sha
from resample_ppo import resample
from stability import (DEV, FINAL, RUNS, STEPS, check_design, check_model, directory,
                       path_for, read, require, select)

WORKERS = 6
# 与开发和规则对手留出集均分离。每四墙轮换一次相对顺序，覆盖庄位 × 6 种排列。
MODEL_WALLS = (74000001, 480)
ORDER = tuple(permutations(("a", "b1", "c1")))
MODELS = ("a", *RUNS)


def protocol(root):
    """锁定补充对手桌及缓存参数，不覆盖训练前登记的 plan.json。"""
    path = root/"final-plan.json"
    start, n = MODEL_WALLS
    require(n % 24 == 0 and start > 70000000 and
            all(start+n <= s or start >= s+m for s, m, _ in FINAL.values()), "模型桌范围错误")
    cfg = dict(versions=read(root/"dev/a-l2.json")["versions"], bot=BOT, workers=WORKERS, resamples=100000,
               model_table=dict(start=start, walls=n, opponents=["a", "b1", "c1"],
                                rotation="relative permutation per four walls; four targets per wall",
                                candidates=list(("l2", *MODELS))))
    if path.exists():
        require(read(path) == cfg, "保留评测与补充测试计划不同")
    else:
        dump(path, cfg)
    return cfg


def validate_dev(root, original):
    rows = read(root/"validation.json")
    selected = read(root/"selection.json")
    control = {k: read(root/"dev"/f"a-{k}.json") for k in DEV}
    require(set(selected) == set(RUNS) and set(rows) == set(MODELS), "缺训练版本")
    for key in MODELS:
        if key != "a":
            require(select(rows[key]) == selected[key], f"{key} 快照选择不一致")
        else:
            require(len(rows[key]) == 1, "A 的验证不完整")
        for row in rows[key]:
            n = row["hands"]
            name = "a" if key == "a" else f"{key}-{n:06}"
            _, digest = check_model(root, key, n, original)
            require(row["checkpoint"] == digest, "验证后权重变化")
            for scene, spec in DEV.items():
                r = read(root/"dev"/f"{name}-{scene}.json")
                verify(r, *spec, digest, 3)
                compare(control[scene], r)
                require(r["summary"]["paired"]["mean_delta"] == row[scene]["delta"], "验证分差变化")
            require(row["score"] == (row["l2"]["delta"]+row["weak"]["delta"])/2, "选型分数错误")
    return selected


def validate_runs(root):
    # 原 B/C 也重验，但只把核验摘要写进本次目录。
    metrics, audits = {}, {}
    parent = path_for(root, "a", 0)
    for key in RUNS:
        folder = directory(root, key)
        summary = audit(parent, folder)
        metrics[key] = read(folder/"training.json")["total"]
        require(summary["hands"] == 100000 and metrics[key]["rounds"] == 160, "未完成 10 万副")
        audits[key] = summary
        print("audit", key, summary["learner_actions"], summary["checked_policy_actions"])
    dump(root/"audits.json", audits)
    return metrics


def job(args):
    root, key, name, hands, scene, original = args
    torch.set_num_threads(1)
    model, digest = check_model(root, key, hands, original)
    path = root/"final"/f"{name}-{scene}.json"
    report = arena_report(path, model, digest, FINAL[scene], WORKERS)
    return name, scene, report["seconds"]


def score(root, original, selected, jobs):
    todo = []
    for scene in FINAL:
        for key in MODELS:
            todo.append((root, key, key, 0 if key == "a" else STEPS[-1], scene, original))
        if scene in DEV:
            for key in RUNS:
                hands = selected[key]["hands"]
                if hands != STEPS[-1]:
                    todo.append((root, key, key+"-best", hands, scene, original))
    # 多进程避免 GIL 影响 Python 回调；同一组评测采用一致的引擎工作线程数。
    with ProcessPoolExecutor(jobs, mp_context=multiprocessing.get_context("spawn")) as pool:
        for i, info in enumerate(pool.map(job, todo)):
            print(i+1, "/", len(todo), *info)


def summarize(deltas, selected=None, reps=100000):
    """每一列为同一面墙。先按训练种子配对，再保留墙间的独立性。"""
    z = {key: np.asarray(x, dtype=np.float64) for key, x in deltas.items()}
    require(set(z) == set(MODELS) and len({v.shape for v in z.values()}) == 1,
            "各版本的墙数不同")
    pairs = np.stack([z[f"c{i}"]-z[f"b{i}"] for i in (1, 2, 3)])
    columns = dict(z)
    spread = {}
    for method in ("b", "c"):
        x = np.stack([z[method+str(i)] for i in (1, 2, 3)])
        columns[method] = x.mean(0)
        columns[method+"_a"] = x.mean(0)-z["a"]
        columns[method+"_new"] = x[1:].mean(0)-x[0]
        spread[method] = float(x.mean(1).std(ddof=1))
        if selected is not None:
            y = np.stack([selected[method+str(i)] for i in (1, 2, 3)])
            columns[method+"_selected"] = y.mean(0)
            columns[method+"_gain"] = (y-x).mean(0)
    if selected is not None:
        columns["selected_cb"] = columns["c_selected"]-columns["b_selected"]
    for i in (1, 2, 3):
        columns[f"cb{i}"] = pairs[i-1]
    columns["cb"] = pairs.mean(0)
    columns["new_cb"] = pairs[1:].mean(0)
    spread["cb"] = float(pairs.mean(1).std(ddof=1))
    return dict(intervals=resample(columns, reps), seed_sd=spread)


def analyze(root, selected, scene):
    folder = root/"final"
    spec = FINAL[scene]
    baseline = read(folder/f"a-{scene}.json")
    require(baseline["versions"] == protocol(root)["versions"], "开发与保留评测的规则引擎版本不同")
    metrics = {"l2": stats(baseline["summary"]["baseline"])}
    deltas, best, times = {}, {}, {}

    def aligned(key, name, n):
        r = read(folder/f"{name}-{scene}.json")
        verify(r, *spec, sha(path_for(root, key, n)), WORKERS)
        compare(baseline, r)
        times[name] = r["seconds"]
        arm = r["summary"]["candidate"]
        metrics[name] = dict(**stats(arm), win_gain=arm["attack"]["mean_win_gain"])
        return np.array([s["mean_delta"] for s in r["seeds"]])

    for key in MODELS:
        deltas[key] = aligned(key, key, 0 if key == "a" else STEPS[-1])
        if scene in DEV and key != "a":
            hands = selected[key]["hands"]
            best[key] = deltas[key] if hands == STEPS[-1] else aligned(key, key+"-best", hands)
    return dict(start=spec[0], walls=spec[1], games=len(times)*spec[1]*8, seconds=sum(times.values()),
                metrics=metrics, **summarize(deltas, best or None))


@torch.inference_mode()
def versus_originals(root, original):
    """固定另外三家为 A、原 B、原 C，每墙按同样顺序轮换候选与 L2 各四座。"""
    start, n = MODEL_WALLS
    config = protocol(root)
    loaded = {k:check_model(root, k, 0 if k=="a" else STEPS[-1], original) for k in MODELS}
    nets = {k:model[0] for k,(model,digest) in loaded.items()}
    digests = {k:digest for k,(_,digest) in loaded.items()}
    order = np.array([ORDER[(w//4) % 6] for w in range(n)])
    scores = {}
    elapsed = 0.
    for k in ("l2", *MODELS):
        path = root/"final"/f"{k}-model.json"
        if not path.exists():
            before = time.monotonic()
            score = np.empty((n, 4), np.int64)
            for seat in range(4):
                roles = np.empty((n, 4), dtype="<U2")
                roles[:, seat] = k
                roles[:, (seat+np.arange(1, 4)) % 4] = order
                bots = np.where(roles=="l2", 2, 0)
                env = native.Batch(start, n, 8, True, bots.tolist(), BOT)
                buf, actors, results = env.frame()
                while actors:
                    x = torch.from_numpy(np.frombuffer(buf, np.uint8).reshape(-1, INPUT).copy())
                    game, who, count = np.asarray(actors).T
                    ids = roles[game, who]
                    picks = np.full(len(x), -1, dtype=int)
                    for label in dict.fromkeys(("a", "b1", "c1", k)):
                        idx = np.flatnonzero(ids==label)
                        if len(idx):
                            logits, _ = nets[label](x[torch.from_numpy(idx)])
                            require(torch.isfinite(logits).all().item(), "模型输出异常")
                            picks[idx] = logits.argmax(1).numpy()
                    require(((picks>=0) & (picks<count)).all(), "模型桌选择异常")
                    buf, actors, results = env.step(picks.tolist())
                require(len(results) == n and all(r is not None and sum(r)==0 for r in results),
                        "模型桌结算异常")
                score[:, seat] = np.asarray(results)[:, seat]
            dump(path, dict(start=start, walls=n, key=k, digests=digests, order=order.tolist(), config=config,
                            seconds=time.monotonic()-before, sixths=score.tolist()))
        report = read(path)
        require(report["start"] == start and report["walls"] == n and report["config"] == config
                and report["order"] == order.tolist()
                and report["digests"] == digests and report["key"] == k, "模型桌缓存不匹配")
        raw = np.asarray(report["sixths"])
        require(raw.shape == (n, 4) and np.issubdtype(raw.dtype, np.integer), "模型桌记录不完整")
        scores[k] = raw.mean(1)/6
        elapsed += report["seconds"]
        print("vs originals", k, float(scores[k].mean()))
    deltas = {k:scores[k]-scores["l2"] for k in MODELS}
    return dict(start=start, walls=n, games=4*n*len(scores), seconds=elapsed,
                metrics={k:dict(net=float(v.mean())) for k,v in scores.items()}, **summarize(deltas))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--jobs", type=int, choices=(1, 2), default=2)
    p.add_argument("--plan-only", action="store_true", help="只登记评测配置和补充模型桌，不进行评测")
    args = p.parse_args()
    root = args.root
    torch.set_num_threads(1)
    original = check_design(root)
    protocol(root)
    if args.plan_only:
        return
    selected = validate_dev(root, original)
    training = validate_runs(root)
    (root/"final").mkdir(exist_ok=True)
    start = time.monotonic()
    score(root, original, selected, args.jobs)
    results = {}
    for scene in FINAL:
        results[scene] = analyze(root, selected, scene)
        print(scene, "C-B", results[scene]["intervals"]["cb"])
        dump(root/"arena-summary.json", results)
    results["model"] = versus_originals(root, original)
    dump(root/"summary.json", dict(training=training, scenes=results, resamples=100000,
                                  selected={k:r["hands"] for k,r in selected.items()},
                                  wall_time_s=time.monotonic()-start))
    print("completed", root)


if __name__ == "__main__":
    main()
