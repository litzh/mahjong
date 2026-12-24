"""M4 纯自博弈或 M5 混合对手池。每轮同步 PPO，按墙轮换一个学习位。"""
import argparse
import copy
import hashlib
import json
import math
from pathlib import Path
import time

import numpy as np
import torch
from torch.nn import functional as F

from bridge import INPUT, SCHEMA, dump, native
from model import ARCH, POINT_SCALE, load
from pool import POOL, Opponents


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def gae(game, old_value, terminal, lam):
    """只对本座的非强制决策折算 GAE，gamma=1。不同牌桌的记录可交错。"""
    adv = np.empty(len(game), dtype=np.float32)
    following = np.array(terminal, dtype=np.float64, copy=True)
    future_adv = np.zeros_like(following)
    for i in range(len(game)-1, -1, -1):
        g = game[i]
        delta = following[g] - old_value[i]
        future_adv[g] = delta + lam*future_adv[g]
        following[g] = old_value[i]
        adv[i] = future_adv[g]
    return adv, adv + old_value


def learner_seats(offset, hands):
    # 庄位每副轮换，学习位每四副轮换。连续 16 副覆盖全部本座/庄位组合。
    return ((offset+np.arange(hands))//4 % 4).astype(np.int64)


@torch.no_grad()
def rollout(policy, cfg, offset, hands, rng, pool=None):
    seats = learner_seats(offset, hands)
    scores = np.empty((hands, 4), dtype=np.int64)
    buffers = {k: [] for k in ("obs", "game", "action", "logp", "value")}
    decisions = calls = 0
    first = cfg["start"] + offset
    infer_s = 0.
    for base in range(0, hands, cfg["tables"]):
        n = min(cfg["tables"], hands-base)
        params = pool.inputs(base, n) if pool else ()
        env = native.Batch(first+base, n, cfg["workers"], policy.aux, *params)
        buf, actors, results = env.frame()
        while actors:
            t = time.monotonic()
            rows = torch.from_numpy(np.frombuffer(buf, np.uint8).reshape(-1, INPUT).copy())
            g, s, count = np.asarray(actors, dtype=np.int64).T
            ids = g + base
            logits, value = pool.forward(policy, rows, ids, s) if pool else policy(rows)
            logp = F.log_softmax(logits, -1)
            picks = torch.multinomial(logp.exp(), 1, generator=rng).squeeze(1)
            if len(g) != len(rows) or (count < 2).any() or (picks.numpy() >= count).any():
                raise RuntimeError("非法策略请求或动作下标")
            use = np.flatnonzero(s == seats[ids])
            if len(use):
                buffers["game"].append(ids[use])
                buffers["obs"].append(rows.numpy()[use])
                buffers["value"].append(value.numpy()[use])
                buffers["action"].append(picks.numpy()[use])
                buffers["logp"].append(logp.numpy()[use, picks.numpy()[use]])
            decisions += len(g)
            calls += 1
            infer_s += time.monotonic() - t
            buf, actors, results = env.step(picks.tolist())
        if len(results) != n or any(r is None or sum(r) != 0 for r in results):
            raise RuntimeError("整副未结束或净分不守恒")
        scores[base:base+n] = results
        if pool:
            pool.record_robots(base, env.robot_counts())

    batch = {k: np.concatenate(v) for k, v in buffers.items()}
    # outcome.delta 是含所有中途支付在内的终局净分，Rust 接口单位为六分之一分。
    net = scores[np.arange(hands), seats] / 6.
    adv, returns = gae(batch["game"], batch["value"], net/POINT_SCALE, cfg["lam"])
    batch.update(adv=adv, returns=returns)
    stats = dict(hands=hands, start=first, decisions=decisions, learning=len(adv), calls=calls,
                 inference_s=infer_s, learner_net=float(net.mean()), net_sd=float(net.std()),
                 without_choice=hands-len(np.unique(batch["game"])))
    extra = dict(wall=np.arange(first, first+hands), seat=seats, scores=scores)
    if pool:
        pool.finish(stats, extra, batch, net)
    return batch, extra, stats


def objective(logits, value, action, old_logp, advantage, returns, cfg):
    logp = F.log_softmax(logits, -1)
    chosen = logp.gather(1, action[:, None]).squeeze(1)
    diff = chosen - old_logp
    ratio = diff.exp()
    clipped = ratio.clamp(1-cfg["clip"], 1+cfg["clip"])
    pg = -torch.minimum(ratio*advantage, clipped*advantage).mean()
    vf = F.mse_loss(value, returns)
    entropy = -(logp.exp()*logp).sum(-1).mean()
    loss = pg + cfg["value_coef"]*vf - cfg["entropy_coef"]*entropy
    metrics = torch.stack((pg, vf, entropy, (ratio-1-diff).mean(),
                           ((ratio-1).abs() > cfg["clip"]).float().mean()))
    return loss, metrics.detach()


def update(net, opt, batch, cfg, rng):
    device = cfg["device"]
    x, a, old, adv, ret = (torch.from_numpy(batch[k]).to(device)
                           for k in ("obs", "action", "logp", "adv", "returns"))
    adv = (adv-adv.mean()) / adv.std(unbiased=False).clamp_min(1e-8)
    totals = torch.zeros(5, device=device)
    steps = 0
    for _ in range(cfg["epochs"]):
        # 打乱在 CPU 上进行。最后一个不足批量的尾批也参与训练。
        perm = torch.randperm(len(a), generator=rng).to(device)
        for ix in perm.split(cfg["batch"]):
            logits, value = net(x.index_select(0, ix))
            loss, metrics = objective(logits, value, a.index_select(0, ix), old.index_select(0, ix),
                                      adv.index_select(0, ix), ret.index_select(0, ix), cfg)
            opt.zero_grad(set_to_none=True)
            loss.backward()
            torch.nn.utils.clip_grad_norm_(net.parameters(), cfg["grad_clip"])
            opt.step()
            totals += metrics * len(ix)
            steps += 1
    if device == "mps":
        torch.mps.synchronize()
    out = (totals/(len(a)*cfg["epochs"])).tolist()
    if not all(map(math.isfinite, out)):
        raise RuntimeError("PPO 更新产生非有限值，沿用上一完整轮的断点")
    return dict(zip(("policy_loss", "value_mse", "entropy", "approx_kl", "clip_fraction"), out),
                optimizer_steps=steps)


def save(path, state):
    tmp = path.with_suffix(".tmp")
    torch.save(state, tmp)
    tmp.replace(path)


def summary(log, elapsed):
    totals = {key: sum(r[key] for r in log) for key in
              ("hands", "learning", "decisions", "calls", "rollout_s", "update_s", "inference_s",
               "optimizer_steps", "without_choice")}
    totals.update(rounds=len(log), elapsed_s=elapsed, hands_s=totals["hands"]/elapsed,
                  learning_s=totals["learning"]/elapsed, mean_batch=totals["decisions"]/totals["calls"])
    if "robot_actions" in log[0]:
        totals["robot_actions"] = sum(r["robot_actions"] for r in log)
        totals["all_actions"] = totals["decisions"]+totals["robot_actions"]
    return totals


def run(parent, root, cfg, resume=False, stop_after=None):
    start_time = time.monotonic()
    torch.set_num_threads(1)
    torch.manual_seed(cfg["seed"])
    rng = torch.Generator().manual_seed(cfg["seed"])
    actor, source = load(parent)
    if "ppo" in source or not actor.aux or source["data"]["ruleset"] != "wuhan-2025-v0.4":
        raise ValueError("需要默认规则和含辅助特征的模型 A")
    d = source["data"]
    if cfg["start"] < d["start"]+d["hands"] and d["start"] < cfg["start"]+cfg["hands"]:
        raise ValueError("自博弈墙与教师示范有重叠")
    cfg = {**cfg, "schema": SCHEMA, "arch": ARCH, "parent_sha256": sha(parent),
           "point_scale": POINT_SCALE, "torch": str(torch.__version__)}
    if cfg["device"] == "mps" and not torch.backends.mps.is_available():
        raise RuntimeError("MPS 不可用")
    net = copy.deepcopy(actor).to(cfg["device"]).train()
    opt = torch.optim.AdamW(net.parameters(), lr=cfg["lr"], weight_decay=0.)
    checkpoint = root/"latest.pt"
    log = []
    previous = 0.
    offset = 0
    snapshots = {"0": cfg["parent_sha256"]}
    if resume:
        ck = torch.load(checkpoint, map_location="cpu", weights_only=True)
        if ck["config"] != cfg:
            raise ValueError("运行配置或模型 A 摘要变化，拒绝混用断点")
        net.load_state_dict(ck["weights"])
        actor.load_state_dict(ck["weights"])
        opt.load_state_dict(ck["optimizer"])
        rng.set_state(ck["rng"])
        log, offset, previous = ck["log"], ck["hands"], ck["elapsed_s"]
        if "pool" in cfg:
            snapshots = ck["snapshots"]
            for version, digest in snapshots.items():
                path = root/"snapshots"/f"{int(version):06}.pt" if int(version) else parent
                if sha(path) != digest:
                    raise ValueError("断点所需历史快照不一致")
        if offset != sum(item["hands"] for item in log) or ck["next_wall"] != cfg["start"]+offset:
            raise ValueError("断点牌墙进度不一致")
        # 若断在 latest.pt 原子替换与写日志之间，最后一轮也能补齐。
        history = root/"training.json"
        if not history.exists() or json.loads(history.read_text())["rounds"] != log:
            dump(history, dict(config=cfg, total=summary(log, previous), rounds=log))
        del ck
    else:
        root.mkdir(parents=True, exist_ok=False)
        (root/"trajectories").mkdir()
        (root/"snapshots").mkdir()
        dump(root/"config.json", cfg)
    print("PPO", root, cfg, "completed", offset)
    while offset < cfg["hands"] and (stop_after is None or len(log)<stop_after):
        i = len(log)+1
        hands = min(cfg["per_round"], cfg["hands"]-offset)
        t = time.monotonic()
        pool = (Opponents(parent, root, cfg, offset, learner_seats(offset, hands), snapshots)
                if "pool" in cfg else None)
        batch, extra, row = rollout(actor, cfg, offset, hands, rng, pool)
        row.update(round=i, rollout_s=time.monotonic()-t)
        path = root/"trajectories"/f"{i:04}.npz"
        tmp = path.with_suffix(".part")
        with tmp.open("wb") as f:
            np.savez(f, **batch, **extra)
        tmp.replace(path)
        t = time.monotonic()
        row.update(update(net, opt, batch, cfg, rng))
        actor.load_state_dict(net.state_dict())
        if not all(torch.isfinite(p).all().item() for p in actor.parameters()):
            raise RuntimeError("权重异常，保留上一轮断点")
        row["update_s"] = time.monotonic()-t
        offset += hands
        log.append(row)
        weights = actor.state_dict()
        if i % 20 == 0 or offset == cfg["hands"]:
            export = dict(schema=SCHEMA, arch=ARCH, aux=True, data=d, epoch=i, ppo=cfg,
                          trained_hands=offset, weights=weights)
            save(root/"snapshots"/f"{offset:06}.pt", export)
            if pool:
                snapshots[str(offset)] = sha(root/"snapshots"/f"{offset:06}.pt")
            if offset == cfg["hands"]:
                save(root/"model.pt", export)
        save(checkpoint, dict(config=cfg, weights=weights, optimizer=opt.state_dict(), snapshots=snapshots,
                              rng=rng.get_state(), log=log, hands=offset, next_wall=cfg["start"]+offset,
                              elapsed_s=previous+time.monotonic()-start_time))
        elapsed = previous+time.monotonic()-start_time
        total = summary(log, elapsed)
        dump(root/"training.json", dict(config=cfg, total=total, rounds=log))
        print(f'{i:03} {offset}/{cfg["hands"]} {total["hands_s"]:.1f} hands/s '
              f'{row["learning"]} learner actions KL={row["approx_kl"]:.5f} '
              f'H={row["entropy"]:.3f} clip={row["clip_fraction"]:.3f} '
              f'rollout={row["rollout_s"]:.2f}s update={row["update_s"]:.2f}s')
    if log:
        print("TOTAL", summary(log, previous+time.monotonic()-start_time))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("parent", type=Path)
    p.add_argument("root", type=Path)
    p.add_argument("--device", choices=["cpu", "mps"], default="mps")
    for k, v in dict(hands=100000, start=21000001, seed=20261225, workers=8, tables=125,
                     per_round=625, batch=512, epochs=3).items():
        p.add_argument("--"+k.replace("_", "-"), type=int, default=v)
    p.add_argument("--resume", action="store_true")
    p.add_argument("--pool", action="store_true", help="M5 混合对手池")
    p.add_argument("--stop-after", type=int)
    args = vars(p.parse_args())
    parent, root = args.pop("parent"), args.pop("root")
    resume, stop_after = args.pop("resume"), args.pop("stop_after")
    if args.pop("pool"):
        args["pool"] = POOL
    if min(v for v in args.values() if isinstance(v, int)) < 1 or args["tables"] > 512 or args["workers"] > 64:
        p.error("数量、种子须为正数，每批至多 512 桌，工作线程至多 64")
    args.update(lr=1e-4, clip=0.2, lam=0.95, gamma=1., grad_clip=0.5, value_coef=0.5, entropy_coef=0.01)
    run(parent, root, args, resume, stop_after)


if __name__ == "__main__":
    main()
