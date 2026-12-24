"""M6 共用实验设计。训练、开发和保留评测各用不同墙段。"""
from collections import Counter
import itertools
import json
from pathlib import Path

import numpy as np
import torch

from bridge import INPUT, dump, native
from compare_ppo import compare, diagnose, stats
from compare_pool import arena_report
from evaluate import check_walls
from model import load
from pool import POOL
from ppo import sha

STEPS = tuple(range(12500, 100001, 12500))
SEEDS = ((20261225, 21000001), (20261226, 25000001), (20261227, 26000001))
RUNS = tuple(method+str(i) for i in (1, 2, 3) for method in ("b", "c"))
DEV = {"l2": (61000001, 128, [2, 2, 2]), "weak": (65000001, 64, [1, 1, 1])}
PROBE = (64000001, 512)
FINAL = {"l2": (71000001, 1024, [2, 2, 2]), "weak": (75000001, 512, [1, 1, 1]),
         "mixed": (72000001, 512, [1, 2, 3])}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read(path):
    return json.loads(path.read_text())


def directory(root, key):
    return {"a": root.parent/"m123-01/student", "b1": root.parent/"m4-01",
            "c1": root.parent/"m5-01"}.get(key, root/key)


def path_for(root, key, hands):
    folder = directory(root, key)
    if key == "a" or hands == STEPS[-1]:
        return folder/"model.pt"
    return folder/"snapshots"/f"{hands:06}.pt"


def check_design(root):
    parent = path_for(root, "a", 0)
    original = read(directory(root, "b1")/"config.json")
    digest = sha(parent)
    require(original["parent_sha256"] == digest, "模型 A 改变")
    ranges = [(start, 100000) for _, start in SEEDS]+[PROBE]
    ranges.extend(x[:2] for x in (*DEV.values(), *FINAL.values()))
    for (s, n), (t, m) in itertools.combinations(ranges, 2):
        require(s+n <= t or t+m <= s, "训练、开发或保留区间重叠")
    require(min(x[0] for x in (PROBE, *DEV.values(), *FINAL.values())) > 55000512,
            "本轮评测必须避开此前各批次")
    plan = dict(start_model=digest, seeds=SEEDS, steps=STEPS, dev=DEV, probe=PROBE, final=FINAL,
                primary="mean(C_i - B_i), i=1,2,3 at 100000 vs 3 L2",
                selection="max((dev_l2 + dev_weak)/2), earliest on ties")
    plan_path = root/"plan.json"
    if plan_path.exists():
        require(read(plan_path) == json.loads(json.dumps(plan)), "实验计划已变")
    else:
        dump(plan_path, plan)
    return original


def check_model(root, key, hands, original):
    path = path_for(root, key, hands)
    net, meta = load(path)
    if key == "a":
        require(hands == 0 and sha(path) == original["parent_sha256"], "起始模型不一致")
    else:
        seed, start = SEEDS[int(key[1])-1]
        cfg = dict(original, seed=seed, start=start)
        if key.startswith("c"):
            cfg["pool"] = POOL
        require(meta["ppo"] == cfg == read(directory(root, key)/"config.json"), f"{key} 配置不同")
        require(meta["trained_hands"] == hands == meta["epoch"]*625, f"{key} 权重进度不符")
        if hands == STEPS[-1]:
            _, last = load(directory(root, key)/"snapshots/100000.pt")
            require(last["ppo"] == cfg and all(torch.equal(last["weights"][k], v)
                    for k, v in meta["weights"].items()), "终点与末轮快照不同")
    for start, n in [PROBE]+[s[:2] for s in (*DEV.values(), *FINAL.values())]:
        check_walls(meta, start, n)
    return (net, meta), sha(path)


def measure(folder, name, model, digest, specs, workers):
    summary = {}
    for key, spec in specs.items():
        report = arena_report(folder/f"{name}-{key}.json", model, digest, spec, workers)
        if name != "a":
            compare(read(folder/f"a-{key}.json"), report)
        s = report["summary"]
        summary[key] = dict(**stats(s["candidate"]), delta=s["paired"]["mean_delta"],
                            games=s["games"], seconds=report["seconds"])
    return summary


@torch.inference_mode()
def probe_data(root, a, digest, workers):
    """固定四家 A 贪心续打到达的可选状态，每个模型对同样的输入作答。"""
    path = root/"probe.npz"
    start, n = PROBE
    if path.exists():
        with np.load(path, allow_pickle=False) as saved:
            require(saved["checkpoint"].item() == digest and saved["range"].tolist() == [start, n],
                    "探针模型或墙号不一致")
            return saved["obs"], saved["action"]
    obs, actions = [], []
    for offset in range(0, n, 128):
        env = native.Batch(start+offset, min(n-offset, 128), workers, a.aux)
        buf, actors, scores = env.frame()
        while actors:
            x = np.frombuffer(buf, np.uint8).reshape(-1, INPUT).copy()
            logits, _ = a(torch.from_numpy(x))
            pick = logits.argmax(1).numpy()
            obs.append(x)
            actions.append(pick)
            buf, actors, scores = env.step(pick.tolist())
        require(all(s is not None and sum(s) == 0 for s in scores), "探针对局未完成")
    x, pa = np.concatenate(obs), np.concatenate(actions)
    tmp = path.with_suffix(".part")
    with tmp.open("wb") as fp:
        np.savez(fp, obs=x, action=pa, checkpoint=digest, range=np.array(PROBE))
    tmp.replace(path)
    return x, pa


@torch.inference_mode()
def probe(net, data):
    x, pa = data
    counts = Counter()
    for start in range(0, len(x), 128):
        sl = slice(start, start+128)
        logits, _ = net(torch.from_numpy(x[sl]))
        require(torch.isfinite(logits).all().item(), "诊断 logits 异常")
        diagnose(x[sl], pa[sl], logits.argmax(1).numpy(), counts)
    return dict(counts)


def select(rows):
    require([r["hands"] for r in rows] == list(STEPS), "快照不全")
    return max(rows, key=lambda r: (r["score"], -r["hands"]))


def validate(root, watch):
    import time
    workers = 3
    torch.set_num_threads(1)
    original = check_design(root)
    folder = root/"dev"
    folder.mkdir(exist_ok=True)
    a, digest = check_model(root, "a", 0, original)
    data = probe_data(root, a[0], digest, workers)
    result = {k: [] for k in ("a", *RUNS)}
    todo = [("a", 0)]+[(k, h) for h in STEPS for k in RUNS]
    while todo:
        ready = []
        for key, hands in todo:
            log = directory(root, key)/"training.json"
            if key == "a" or log.exists() and read(log)["total"]["hands"] >= hands:
                ready.append((key, hands))
        if not ready:
            if not watch:
                raise ValueError("训练尚未完成，用 --watch 跟踪新快照")
            time.sleep(3)
            continue
        # 先做 A，再优先处理刚到达的新种子快照，旧版 B、C 补测填空档。
        key, hands = min(ready, key=lambda pair: (pair[0] in ("b1", "c1"), pair[1]))
        name = key if key == "a" else f"{key}-{hands:06}"
        model, digest = check_model(root, key, hands, original)
        metrics = measure(folder, name, model, digest, DEV, workers)
        score = (metrics["l2"]["delta"]+metrics["weak"]["delta"])/2
        row = dict(hands=hands, checkpoint=digest, score=score, probe=probe(model[0], data), **metrics)
        result[key].append(row)
        todo.remove((key, hands))
        dump(root/"validation.json", result)
        print(name, "dev", score, "L2", metrics["l2"]["delta"], "L1", metrics["weak"]["delta"])
    chosen = {k:select(result[k]) for k in RUNS}
    dump(root/"selection.json", chosen)
    print("dev selected", {k:r["hands"] for k,r in chosen.items()})


if __name__ == "__main__":
    import argparse
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--watch", action="store_true")
    args = p.parse_args()
    validate(args.root, args.watch)
