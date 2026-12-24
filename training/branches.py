"""M3 专项配对诊断，输出每个局面及每次分支结算。"""
import argparse
import json
import time
from pathlib import Path
from bridge import native, dump


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=Path)
    p.add_argument("--stop-loss", action="store_true", help="单独检查主动放小炮提案")
    for key, default in dict(wall_start=9100001, walls=1024, bot_seed=9200001, sample_seed=9300001,
                             positions=64, samples=16, workers=8, max_wall_left=60).items():
        p.add_argument("--"+key.replace("_", "-"), type=int, default=default)
    cfg = vars(p.parse_args())
    output = cfg.pop("output")
    if output.exists():
        p.error("结果路径已存在，请更换输出文件名")
    start = time.monotonic()
    result = json.loads(native.diagnose(json.dumps(cfg)))
    result["elapsed_s"] = time.monotonic() - start
    output.parent.mkdir(parents=True, exist_ok=True)
    dump(output, result)
    print(result["status"], result["elapsed_s"])
    for name, group in result["groups"].items():
        print(name, {k: v for k, v in group.items() if k not in ("rows", "baseline", "candidate")})


if __name__ == "__main__":
    main()
