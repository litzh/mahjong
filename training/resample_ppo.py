"""保留原有 2,000 次区间，在同一批墙上增加重抽次数，检验端点的数值稳定性。"""
import argparse
import json
from pathlib import Path

import numpy as np

from bridge import dump
from compare_ppo import ARENAS, BOT, compare, verify


def resample(columns, repetitions=100000):
    # 按面墙共享抽样下标，分块控制内存。原有 B-A 的前 2,000 次与这里相同。
    rng = np.random.default_rng(BOT)
    n = len(next(iter(columns.values())))
    result = {k: np.empty(repetitions) for k in columns}
    for i in range(0, repetitions, 500):
        rows = rng.integers(n, size=(min(500, repetitions-i), n))
        for k, x in columns.items():
            result[k][i:i+len(rows)] = x[rows].mean(1)
    lo, hi = repetitions*25//1000-1, repetitions*975//1000-1
    return {k: dict(mean_delta=float(columns[k].mean()), ci95=np.sort(z)[[lo, hi]].tolist())
            for k, z in result.items()}


def outcomes(report):
    def indicators(pair):
        result = pair["candidate"]
        win = result["winner"] == pair["target"]
        source = result["source"] or {}
        dealt_in = source.get("type") == "dian_pao" and source["from"] == pair["target"]
        return win, win and result["jin_ding"], dealt_in
    return np.array([[indicators(p) for p in wall["pairs"]] for wall in report["seeds"]]).mean(1).T


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    args = p.parse_args()
    out = args.root/"evaluation"
    summary = json.loads((out/"summary.json").read_text())
    digests = summary["checkpoints"]
    result = dict(checkpoints=digests, seed=BOT, resamples=100000)
    for key, config in ARENAS.items():
        a, b = [json.loads((out/f"{key}-{name}.json").read_text()) for name in ("a", "b")]
        for name, report in (("a", a), ("b", b)):
            verify(report, *config, digests[name], summary["workers"])
        if compare(a, b) != summary[key]:
            raise ValueError("与原评测摘要不符")
        x, y = (np.array([s["mean_delta"] for s in r["seeds"]]) for r in (a, b))
        hu, gold, dealt = outcomes(b)-outcomes(a)
        result[key] = resample(dict(b_a=y-x, b_l2=y, a_l2=x, hu_b_a=hu, gold_b_a=gold, dealt_b_a=dealt))
        print(key, result[key])
    d = json.loads((out/"direct.json").read_text())
    if d["checkpoints"] != digests or len(d["records"]) != summary["direct"]["b_a"]["samples"]:
        raise ValueError("直接对战权重或墙数不匹配")
    result["direct"] = resample(dict(b_a=np.array([r["mean_delta"] for r in d["records"]])))
    print("direct", result["direct"])
    dump(out/"sensitivity.json", result)


if __name__ == "__main__":
    main()
