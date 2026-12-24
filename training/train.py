"""完整墙划分，模仿 L2 的合法动作分布，并回归本座终局净分。"""
import argparse
import hashlib
import json
import math
import time
from pathlib import Path
import numpy as np
import torch
from torch.nn import functional as F
from bridge import SCHEMA, STATE, ACTION, INPUT, MAX_ACTIONS, ROW, dump
from model import Student, POINT_SCALE, ARCH


def dataset(folder, holdout):
    index = (folder / "manifest.json").read_bytes()
    manifest = json.loads(index)
    cfg = manifest["config"]
    if (cfg["schema"] != SCHEMA or cfg["row_bytes"] != ROW or
            not 0 < holdout < cfg["hands"]):
        raise ValueError("数据版本或保留墙数不符")
    data = np.empty((manifest["decisions"], ROW), dtype=np.uint8)
    counts = []
    i = 0
    for shard in manifest["shards"]:
        if cfg["start"] + len(counts) != shard["start"]:
            raise ValueError("牌墙不连续")
        blob = (folder / f'{shard["start"]}.bin').read_bytes()
        n = sum(shard["counts"])
        if len(blob) != n*ROW or hashlib.sha256(blob).hexdigest() != shard["sha256"]:
            raise ValueError("分片校验失败")
        data[i:i+n] = np.frombuffer(blob, np.uint8).reshape(n, ROW)
        counts.extend(shard["counts"])
        i += n
    if len(counts) != cfg["hands"] or i != len(data):
        raise ValueError("采集尚未完成")
    cut = sum(counts[:-holdout])
    return (torch.from_numpy(data), torch.from_numpy(data[:, -4:].copy().view("<i4").flatten()).float()
            / (6*POINT_SCALE), cut, cfg, hashlib.sha256(index).hexdigest())


def targets(rows):
    y = rows[:, INPUT:INPUT+MAX_ACTIONS].float()
    return y / y.sum(1, keepdim=True)


@torch.inference_mode()
def validate(net, rows, net_score, device, batch):
    net.eval()
    outputs = [net(b.to(device)) for b in rows.split(batch)]
    logits, value = [torch.cat(v).cpu() for v in zip(*outputs)]
    y = targets(rows)
    idx = torch.arange(len(rows))
    pred = logits.argmax(1)
    label = rows[:, -6].long()
    kinds = rows[:, STATE:INPUT].reshape(-1, MAX_ACTIONS, ACTION)[:, :, :10].float()
    legal = kinds.sum(-1) > 0
    if not (legal[idx, pred].all() and legal[idx, label].all() and
            (legal.sum(1) == rows[:, -7]).all() and (y[idx, label] > 0).all()):
        raise RuntimeError("掩码、标签或动作下标错误")
    same = pred == label
    def rate(mask):
        return float(same[mask].float().mean()) if mask.any() else None
    return dict(ce=float(F.cross_entropy(logits, y)),
                accuracy=float(same.float().mean()),
                top_tie_aware=float((y[idx, pred] == y.amax(1)).float().mean()),
                legal_support=float((y[idx, pred] > 0).float().mean()),
                turn_accuracy=rate(rows[:, -5] == 0),
                claim_accuracy=rate(rows[:, -5] == 1),
                hu_recall=rate(kinds[:, :, 8].amax(1) > 0),
                value_rmse=float((value-net_score).square().mean().sqrt())*POINT_SCALE,
                zero_rmse=float(net_score.square().mean().sqrt())*POINT_SCALE)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--device", choices=["mps", "cpu"], default="mps")
    p.add_argument("--raw", action="store_true")
    p.add_argument("--epochs", type=int, default=5)
    p.add_argument("--batch", type=int, default=1024)
    p.add_argument("--holdout", type=int, default=1000)
    p.add_argument("--seed", type=int, default=20261224)
    args = p.parse_args()
    if args.epochs <= 0 or args.batch <= 0:
        p.error("训练轮次和批量须为正数")
    device = args.device
    if device == "mps" and not torch.backends.mps.is_available():
        p.error("当前环境无法访问 MPS，需要 CPU 时显式传 --device cpu")
    torch.manual_seed(args.seed)
    torch.set_num_threads(3)
    start = time.monotonic()
    rows, scores, cut, cfg, digest = dataset(args.root/"data", args.holdout)
    net = Student(aux=not args.raw).to(device)
    folder = args.root / ("raw" if args.raw else "student")
    folder.mkdir(exist_ok=False)
    model_path = folder/"model.pt"
    opt = torch.optim.AdamW(net.parameters(), lr=0.001, weight_decay=0.01)
    schedule = torch.optim.lr_scheduler.CosineAnnealingLR(
        opt, args.epochs*math.ceil(cut/args.batch), eta_min=0.00005)
    meta = dict(schema=SCHEMA, arch=ARCH, aux=net.aux, manifest=digest, data=cfg,
                holdout=args.holdout, seed=args.seed, epochs=args.epochs, batch=args.batch,
                train_rows=cut, val_rows=len(rows)-cut, parameters=sum(w.numel() for w in net.parameters()),
                torch=str(torch.__version__), device=device)
    print(meta)
    log = dict(meta=meta, prepare_s=time.monotonic()-start, epochs=[])
    best = math.inf
    for epoch in range(1, args.epochs+1):
        net.train()
        t = time.monotonic()
        total = torch.zeros((), device=device)
        for idx in torch.randperm(cut).split(args.batch):
            batch = rows.index_select(0, idx).to(device)
            score = scores.index_select(0, idx).to(device)
            opt.zero_grad(set_to_none=True)
            logits, value = net(batch)
            ce = F.cross_entropy(logits, targets(batch))
            loss = ce + 0.1*F.mse_loss(value, score)
            loss.backward()
            torch.nn.utils.clip_grad_norm_(net.parameters(), 2.)
            opt.step()
            schedule.step()
            total += ce.detach()*len(idx)
        if device == "mps":
            torch.mps.synchronize()
        elapsed = time.monotonic()-t
        result = validate(net, rows[cut:], scores[cut:], device, args.batch)
        result.update(epoch=epoch, train_ce=float(total)/cut, train_s=elapsed, decisions_s=cut/elapsed)
        if not all(math.isfinite(v) for v in result.values() if v is not None):
            raise RuntimeError("模型数值异常")
        if result["ce"] < best:
            best = result["ce"]
            log["best_epoch"] = epoch
            tmp = model_path.with_suffix(".tmp")
            torch.save({**meta, "epoch": epoch, "weights": {k:v.cpu() for k,v in net.state_dict().items()}}, tmp)
            tmp.replace(model_path)
        log["epochs"].append(result)
        log["elapsed_s"] = time.monotonic()-start
        dump(folder/"training.json", log)
        print(result)


if __name__ == "__main__":
    main()
