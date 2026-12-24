"""M5 留出评测。同墙核对 A、B、C 与 L2，再测 C 直接对三家 A 或三家 B。"""
import argparse
import json
from pathlib import Path

import numpy as np
import torch

from bridge import dump
from compare_ppo import ARENAS, BOT, compare, direct, stats, verify
from evaluate import check_walls, play_arena
from model import load
from ppo import sha
from resample_ppo import outcomes, resample


def read(path):
    return json.loads(path.read_text())


def arena_report(path, model, digest, spec, workers):
    start, n, levels = spec
    if path.exists():
        result = read(path)
    else:
        result = play_arena(*model, digest, start, n, BOT, workers, levels)
    verify(result, *spec, digest, workers)
    if not path.exists():
        dump(path, result)
    return result


def analyze(reports, spec, repetitions):
    start, n, levels = spec
    control = reports["a"]
    for key, r in reports.items():
        if key != "a":
            # 核对每墙四座的公共 L2 基准完全相同。
            compare(control, r)
    rows = {m: r["summary"]["candidate"] for m, r in reports.items()}
    rows["l2"] = control["summary"]["baseline"]
    metrics = {}
    for m, arm in rows.items():
        metrics[m] = dict(**stats(arm), win_gain=arm["attack"]["mean_win_gain"])
    deltas = {m: np.asarray([s["mean_delta"] for s in r["seeds"]]) for m, r in reports.items()}
    columns = {m+"_l2": v for m, v in deltas.items()}
    for m, ref in [("b", "a"), ("c", "a"), ("c", "b"), ("matched", "b")]:
        if m in deltas:
            columns[m+"_"+ref] = deltas[m]-deltas[ref]
    hu, gold, dealt = outcomes(reports["c"])-outcomes(reports["b"])
    columns.update(hu_c_b=hu, gold_c_b=gold, dealt_c_b=dealt)
    return dict(start=start, levels=levels, walls=n, metrics=metrics, intervals=resample(columns, repetitions),
                games=sum(r["summary"]["games"] for r in reports.values()),
                seconds=sum(r["seconds"] for r in reports.values()))


def direct_report(path, models, digests, ref, start, n, workers, repetitions):
    if path.exists():
        d = read(path)
    else:
        probe = models["b"][0] if ref == "a" else None
        d = direct(models[ref][0], models["c"][0], start, n, workers, probe)
        # direct 的 a、b 是两局部对战角色，此处写入文件时换成实际模型名。
        for item in d["records"]:
            baseline, candidate = item.pop("a_sixths"), item.pop("b_sixths")
            item[ref+"_sixths"], item["c_sixths"] = baseline, candidate
        rmse = d.pop("rmse")
        d["rmse"] = {"zero": rmse["zero"], ref: rmse["a"], "c": rmse["b"]}
        d["baseline"], d["checkpoints"] = ref, digests
        d.pop("b_a")
        d["decisions"] = d["choices"]["decisions"]
        d["changed"] = d["choices"]["changed"]
        diagnostics = {}
        for kind in ("keep_pi", "keep_lai", "skip_hu"):
            choices = d["choices"]
            counts = {"opportunities": choices[kind], ref: choices["a_"+kind], "c": choices["b_"+kind]}
            if ref == "a":
                counts["b"] = d["probe"]["b_"+kind]
            diagnostics[kind] = counts
        d["choices"] = diagnostics
        if ref == "a":
            d["b_changed"] = d.pop("probe")["changed"]
    if (d["checkpoints"] != digests or d["baseline"] != ref or d["games"] != 5*n
            or [item["wall"] for item in d["records"]] != list(range(start, start+n))):
        raise ValueError("直接对战的对手或牌墙不一致")
    for item in d["records"]:
        baseline, candidate = item[ref+"_sixths"], item["c_sixths"]
        if (len(baseline) != 4 or len(candidate) != 4 or sum(baseline) != 0
                or sum(candidate)/24 != item["mean_delta"]):
            raise ValueError("直接对战的结算记录错误")
    if not path.exists():
        dump(path, d)
    net = np.asarray([r["mean_delta"] for r in d.pop("records")])
    return dict(**d, walls=n, interval=resample(dict(delta=net), repetitions)["delta"])


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("parent", type=Path)
    p.add_argument("reference", type=Path, help="M4 的训练目录")
    p.add_argument("root", type=Path, help="M5 的训练目录")
    p.add_argument("--workers", type=int, default=8)
    p.add_argument("--smoke", action="store_true", help="独立的四墙冒烟测试")
    args = p.parse_args()
    torch.set_num_threads(1)
    out = args.root/("evaluation-smoke" if args.smoke else "evaluation")
    out.mkdir(exist_ok=True)
    paths = {"a": args.parent, "b": args.reference/"model.pt", "c": args.root/"model.pt"}
    if not args.smoke:
        paths["matched"] = args.root/"matched.pt"
    models = {k: load(v) for k, v in paths.items()}
    digests = {k: sha(v) for k, v in paths.items()}
    for k, (model, meta) in models.items():
        if meta["data"] != models["a"][1]["data"] or not model.aux:
            p.error("学生特征或示范来源不同")
        if k != "a":
            cfg = meta["ppo"]
            if cfg["parent_sha256"] != digests["a"] or ("pool" in cfg) != (k != "b"):
                p.error("训练起点或训练方法不匹配")
            if k != "matched" and meta["trained_hands"] != cfg["hands"]:
                p.error("正式对比需要最终权重")
    result = dict(checkpoints=digests, workers=args.workers, resamples=2000 if args.smoke else 100000,
                  arenas={}, direct={})
    if not args.smoke:
        matched = read(args.root/"matched.json")
        b, c = (read(root/"training.json") for root in (args.reference, args.root))
        sums = np.cumsum([r["learning"] for r in c["rounds"]])
        i = int(np.argmin(abs(sums-b["total"]["learning"])))
        if (matched["reference"] != digests["b"] or matched["checkpoint"] != digests["matched"]
                or matched["target"] != b["total"]["learning"] or matched["learning"] != sums[i]
                or matched["round"] != i+1 or models["matched"][1]["epoch"] != i+1
                or models["matched"][1]["trained_hands"] != matched["hands"]
                or models["matched"][1]["ppo"] != c["config"]
                or {k:v for k,v in c["config"].items() if k!="pool"} != b["config"]):
            p.error("有效决策数匹配或训练配置校验失败")
        result.update(matched=matched, training=dict(b=b["total"], c=c["total"]))
    # 与 M4 保留集分离，全部从 A 庄开局。各组轮换四座，唯一主项为三家 L2 上的 C 减 B。
    shift = 10000000+(100000 if args.smoke else 0)
    for name in ("l2", "weak", "mixed"):
        start, n, levels = ARENAS[name]
        start += shift
        n = 4 if args.smoke else n
        spec = start, n, levels
        reports = {}
        for k, model in models.items():
            if k == "matched" and name == "mixed":
                continue
            check_walls(model[1], start, n)
            r = arena_report(out/f"{name}-{k}.json", model, digests[k], spec, args.workers)
            reports[k] = r
            print(name, k, "seconds", r["seconds"], "net - L2", r["summary"]["paired"]["mean_delta"])
        result["arenas"][name] = analyze(reports, spec, result["resamples"])
        print(name, "C-B", result["arenas"][name]["intervals"]["c_b"])
    n = 4 if args.smoke else 1024
    for ref, start in (("b", 36000001+shift), ("a", 34000001+shift)):
        for _, meta in models.values():
            check_walls(meta, start, n)
        d = direct_report(out/f"direct-{ref}.json", models, digests, ref, start, n,
                          args.workers, result["resamples"])
        result["direct"][ref] = d
        print("direct", ref, d["interval"], d["choices"])
    dump(out/"summary.json", result)


if __name__ == "__main__":
    main()
