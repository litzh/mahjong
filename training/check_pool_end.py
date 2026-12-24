"""事后诊断。对照决策数匹配的快照和终点，再用单独两段新墙检查末段变化。"""
import argparse
from pathlib import Path

import numpy as np
import torch

from bridge import dump
from compare_pool import arena_report, read
from compare_ppo import ARENAS, compare, verify
from evaluate import check_walls
from model import load
from ppo import sha
from resample_ppo import resample


def shift(early, final):
    compare(early, final)
    x, y = (np.array([r["mean_delta"] for r in data["seeds"]]) for data in (early, final))
    return resample(dict(final_matched=y-x, final_l2=y, matched_l2=x))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    args = p.parse_args()
    torch.set_num_threads(1)
    source = args.root/"evaluation"
    out = source/"validation"
    out.mkdir(exist_ok=True)
    workers = 8
    files = dict(matched=args.root/"matched.pt", c=args.root/"model.pt")
    digests = {k: sha(v) for k, v in files.items()}
    if digests["matched"] != read(args.root/"matched.json")["checkpoint"]:
        p.error("辅助快照不一致")
    models = {k: load(v) for k, v in files.items()}
    if models["matched"][1]["ppo"] != models["c"][1]["ppo"]:
        p.error("两个版本训练配置不同")
    result = dict(checkpoints=digests, resamples=100000)
    for name in ("l2", "weak"):
        start, n, levels = ARENAS[name]
        original, repeat = [], []
        extra = start+20000000
        for k, model in models.items():
            old = read(source/f"{name}-{k}.json")
            verify(old, start+10000000, n, levels, digests[k], workers)
            original.append(old)
            check_walls(model[1], extra, n)
            spec = extra, n, levels
            report = arena_report(out/f"{name}-{k}.json", model, digests[k], spec, workers)
            repeat.append(report)
            print(name, k, report["seconds"], report["summary"]["paired"]["mean_delta"])
        result[name] = dict(start=extra, walls=n, original=shift(*original), repeat=shift(*repeat),
                            seconds=sum(r["seconds"] for r in repeat), games=n*16)
        print(name, result[name])
    dump(out/"summary.json", result)


if __name__ == "__main__":
    main()
