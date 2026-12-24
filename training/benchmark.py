"""在相同的多批新墙上测冻结的四家整副推理吞吐，统计所有尾批和回放开销。"""
import argparse
import hashlib
from pathlib import Path
import torch
from bridge import dump
from evaluate import benchmark
from model import load


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--tables", type=int, default=128)
    parser.add_argument("--rounds", type=int, default=16)
    parser.add_argument("--workers", type=int, default=8)
    parser.add_argument("--start", type=int, default=18000001)
    args = parser.parse_args()
    if min(args.rounds, args.start, args.workers, args.tables) < 1:
        parser.error("参数必须为正")
    output = args.root / f"benchmark-{args.start}-{args.tables}-{args.rounds}.json"
    if output.exists():
        parser.error("已有同名测速结果")
    torch.set_num_threads(1)
    nets = {}
    reports = {}
    for name in ("student", "raw"):
        path = args.root / name / "model.pt"
        nets[name], meta = load(path)
        reports[name] = dict(checkpoint=hashlib.sha256(path.read_bytes()).hexdigest(), trials=[])
        benchmark(nets[name], args.start-1 if args.start > 1 else 1, 1, args.workers)
    for i in range(args.rounds):
        for name in (list(nets) if i % 2 == 0 else list(reversed(nets))):
            trial = benchmark(nets[name], args.start+i*args.tables, args.tables, args.workers,
                              warmup=False)
            reports[name]["trials"].append(trial)
    for name, report in reports.items():
        totals = {key: sum(t[key] for t in report["trials"])
                  for key in ("hands", "decisions", "seconds", "calls", "inference_s")}
        totals.update(hands_s=totals["hands"]/totals["seconds"],
                      decisions_s=totals["decisions"]/totals["seconds"],
                      mean_batch=totals["decisions"]/totals["calls"])
        report["total"] = totals
        print(name, totals)
    dump(output, reports)


if __name__ == "__main__":
    main()
