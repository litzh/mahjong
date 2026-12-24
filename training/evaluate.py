"""用冻结模型运行批量四家自战测速和原有 arena 单座替换评测。"""
import argparse
from pathlib import Path
import time
import json
import hashlib
import numpy as np
import torch
from bridge import INPUT, native, dump
from model import load


def benchmark(net, start, hands, workers, warmup=True):
    """固定并行桌数，记录含创建、掩码、特征、传输、推理、结算和逐桌回放的速度。"""
    def play(n):
        before = time.monotonic()
        batch = native.Batch(start, n, workers, net.aux)
        buf, actors, scores = batch.frame()
        count = calls = 0
        inference = 0.
        while actors:
            t = time.monotonic()
            x = torch.from_numpy(np.frombuffer(buf, np.uint8).reshape(-1, INPUT).copy())
            with torch.inference_mode():
                logits, _ = net(x)
                picks = logits.argmax(1).tolist()
            inference += time.monotonic()-t
            calls += 1
            count += len(actors)
            if len(picks) != len(actors) or any(i >= a[2] for i, a in zip(picks, actors)):
                raise RuntimeError("非法模型动作")
            buf, actors, scores = batch.step(picks)
        elapsed = time.monotonic()-before
        if len(scores) != n or not all(s is not None and sum(s) == 0 for s in scores):
            raise RuntimeError("结算未完成或分数不守恒")
        return dict(hands=n, decisions=count, seconds=elapsed, hands_s=n/elapsed,
                    effective_s=count/elapsed, calls=calls, mean_batch=count/calls,
                    inference_s=inference, workers=workers, start=start)
    if warmup:
        play(min(4, hands))
    return play(hands)


def check_walls(meta, start, walls):
    for data in (meta["data"], meta.get("ppo")):
        if data and start < data["start"]+data["hands"] and data["start"] < start+walls:
            raise ValueError("评测牌墙与示范或自博弈训练范围重叠")


def play_arena(net, meta, digest, start, walls, bot, workers, opponents):
    check_walls(meta, start, walls)

    @torch.inference_mode()
    def predict(blob):
        x = torch.from_numpy(np.frombuffer(blob, np.uint8).copy())
        logits, _ = net(x.reshape(1, INPUT))
        if not torch.isfinite(logits).all():
            raise ValueError("评测 logits 非有限值")
        return int(logits.argmax(1).item())

    params = dict(ruleset=meta["data"]["ruleset"], rules={},
                  candidate=dict(checkpoint=digest, aux=net.aux), baseline=dict(level=2),
                  opponents=[dict(level=i) for i in opponents],
                  wall_seeds=[str(start+i) for i in range(walls)],
                  bot_seed=str(bot), workers=workers, timing=True, records="representative")
    t = time.monotonic()
    report = json.loads(native.arena(json.dumps(params), predict))
    report["seconds"] = time.monotonic()-t
    if report["status"] != "ok" or len(report["seeds"]) != walls:
        raise RuntimeError(str(report["failures"])[:1500])
    report["checkpoint_epoch"] = meta["epoch"]
    report["different_pairs"] = sum(pair["first_difference"] is not None
                                    for wall in report["seeds"] for pair in wall["pairs"])
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("--start", type=int, default=12000001)
    parser.add_argument("--walls", type=int, default=512)
    parser.add_argument("--bot", type=int, default=13000001)
    parser.add_argument("--workers", type=int, default=8)
    parser.add_argument("--mixed", action="store_true")
    parser.add_argument("--tables", type=int, default=128)
    args = parser.parse_args()
    if args.walls <= 1 or not 1 <= args.workers <= 64 or not 0 <= args.tables <= 512 or args.start < 1:
        parser.error("评测参数不合法")
    name = "mixed" if args.mixed else "l2"
    output = args.model.parent/f"arena-{name}-{args.start}-{args.walls}.json"
    if output.exists():
        parser.error("已存在对应评测文件，请换一批墙")
    torch.set_num_threads(1)
    net, meta = load(args.model)
    digest = hashlib.sha256(args.model.read_bytes()).hexdigest()
    check_walls(meta, args.start, args.walls)
    candidate = dict(checkpoint=digest, aux=net.aux)
    speed = None
    if args.tables:
        speed = benchmark(net, 14000001, args.tables, args.workers)
        print("batch", speed)
        dump(output.with_suffix(".batch.json"), dict(model=candidate, **speed))

    report = play_arena(net, meta, digest, args.start, args.walls, args.bot, args.workers,
                        [1, 2, 3] if args.mixed else [2, 2, 2])
    report["batch"] = speed
    dump(output, report)
    print("elapsed", report["seconds"], "diff", report["different_pairs"], report["summary"]["paired"])
    for arm in ("candidate", "baseline"):
        s = report["summary"][arm]
        print(arm, "net", s["mean_net"], "hu", s["attack"]["hu"]["rate"], "live",
              s["progress"]["first_live_wait"]["reached"]["rate"], "discard loss", s["defense"]["dian_pao"]["rate"])


if __name__ == "__main__":
    main()
