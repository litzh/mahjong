"""训练期间额外保留一个学习决策数最接近 B 的整轮快照。只看计数，不读取评测结果。"""
import argparse
import json
from pathlib import Path
import time

import torch

from bridge import dump
from model import load
from ppo import save, sha


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("reference", type=Path, help="B 的目录")
    p.add_argument("root", type=Path, help="正在训练的 C 的目录")
    args = p.parse_args()
    root = args.root
    ref = json.loads((args.reference/"training.json").read_text())
    _, b = load(args.reference/"model.pt")
    target = ref["total"]["learning"]
    if b["ppo"] != ref["config"] or b["trained_hands"] != ref["total"]["hands"]:
        p.error("B 的训练日志不匹配")
    output = root/"matched.pt"
    if output.exists():
        p.error("已有匹配快照")
    previous = None
    print("目标学习决策数", target)
    last = 0
    while True:
        report = json.loads((root/"training.json").read_text())
        cfg = report["config"]
        if cfg.get("pool") is None or cfg["parent_sha256"] != b["ppo"]["parent_sha256"]:
            p.error("需要从同一个 A 开始训练的 B、C")
        total = report["total"]
        if total["hands"] == last or (total["learning"] < .95*target and total["hands"] < cfg["hands"]):
            time.sleep(1)
            continue
        state = torch.load(root/"latest.pt", map_location="cpu", weights_only=True)
        if state["hands"] != total["hands"]:
            time.sleep(.2)
            continue
        if state["config"] != cfg or state["log"] != report["rounds"]:
            p.error("断点与日志不匹配")
        last = state["hands"]
        current = (total["learning"], state)
        if current[0] >= target or last == cfg["hands"]:
            nearest = min((previous, current) if previous else [current], key=lambda z: abs(z[0]-target))
            learning, chosen = nearest
            sums = [0]
            for r in state["log"]:
                sums.append(sums[-1]+r["learning"])
            if abs(learning-target) != min(abs(v-target) for v in sums):
                p.error("错过最近一轮，请提前启动本程序")
            epoch = len(chosen["log"])
            save(output, dict(schema=b["schema"], arch=b["arch"], aux=b["aux"], data=b["data"],
                              epoch=epoch, ppo=cfg, trained_hands=chosen["hands"], weights=chosen["weights"]))
            result = dict(reference=sha(args.reference/"model.pt"), checkpoint=sha(output),
                          target=target, learning=learning, round=epoch, hands=chosen["hands"])
            dump(root/"matched.json", result)
            print(result)
            break
        previous = current


if __name__ == "__main__":
    main()
