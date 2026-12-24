"""L2 整副示范，每个分片覆盖不相交的连续墙种子，成功后原子发布。"""
import argparse
from pathlib import Path
import time
import json
import hashlib
from bridge import native, dump, ROW, SCHEMA


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--start", type=int, default=10000001)
    p.add_argument("--hands", type=int, default=20000)
    p.add_argument("--bot", type=int, default=11000001)
    p.add_argument("--workers", type=int, default=8)
    p.add_argument("--chunk", type=int, default=256)
    args = p.parse_args()
    if not (args.start > 0 and args.hands > 1 and 1 <= args.chunk <= 1024 and 1 <= args.workers <= 64):
        p.error("非法采样参数")
    folder = args.root / "data"
    folder.mkdir(parents=True, exist_ok=True)
    config = dict(schema=SCHEMA, ruleset="wuhan-2025-v0.4", replay=6, teacher="L2", start=args.start,
                  hands=args.hands, bot_seed=args.bot, chunk=args.chunk, row_bytes=ROW)
    index = folder / "manifest.json"
    manifest = json.loads(index.read_text()) if index.exists() else dict(config=config, shards=[])
    if manifest["config"] != config:
        p.error("目标目录已存在其他采样配置")
    shards = manifest["shards"]
    before = time.monotonic()
    finished = 0
    for i, offset in enumerate(range(0, args.hands, args.chunk)):
        start = args.start + offset
        n = min(args.hands - offset, args.chunk)
        path = folder / f"{start}.bin"
        if i < len(shards):
            if hashlib.sha256(path.read_bytes()).hexdigest() != shards[i]["sha256"]:
                raise RuntimeError(f"文件校验失败 {path}")
            continue
        t = time.monotonic()
        data, counts = native.collect(start, n, args.bot, args.workers)
        elapsed = time.monotonic() - t
        if len(counts) != n or sum(counts)*ROW != len(data) or min(counts) <= 0:
            raise RuntimeError("牌局记录长度无效")
        tmp = path.with_suffix(".part")
        tmp.write_bytes(data)
        tmp.replace(path)
        shards.append(dict(start=start, counts=counts, sha256=hashlib.sha256(data).hexdigest(),
                           workers=args.workers, seconds=elapsed))
        finished += n
        manifest["decisions"] = sum(sum(s["counts"]) for s in shards)
        manifest["sampler_s"] = sum(s["seconds"] for s in shards)
        manifest["hands_s"] = (offset+n)/manifest["sampler_s"]
        dump(index, manifest)
        if i % 4 == 0 or offset+n == args.hands:
            print(f'{offset+n}/{args.hands} hands, {manifest["decisions"]} decisions, '
                  f'{manifest["hands_s"]:.1f} hands/s, {time.monotonic()-before:.1f}s this run')
    print(f'new={finished} elapsed={time.monotonic()-before:.3f}s')


if __name__ == "__main__":
    main()
