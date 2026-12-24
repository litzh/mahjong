"""逐轮只读核对轨迹、终局奖励、旧策略概率和断点，写出一份验收摘要。"""
import argparse
import json
from pathlib import Path

import numpy as np
import torch

from bridge import ACTION, INPUT, MAX_ACTIONS, STATE, dump
from model import POINT_SCALE, load
from pool import GROUPS, layout
from ppo import sha


def require(condition, message):
    if not condition:
        raise ValueError(message)


def lambda_returns(games, value, terminal, lam):
    # 与训练中累加优势的实现独立，直接从本座下一步价值和下一步回报递推。
    result = np.empty(len(value), dtype=np.float64)
    following = terminal.copy()
    for i in range(len(value)-1, -1, -1):
        g = games[i]
        result[i] = following[g]
        following[g] = (1-lam)*float(value[i])+lam*result[i]
    return result


def audit_pool(ck, root, data):
    cfg, log = data["config"], data["rounds"]
    snapshots = {"0": cfg["parent_sha256"]}
    groups = {k: dict(hands=0, learning=0, net_sum=0.) for k in GROUPS}
    positions = np.zeros((8, 3), dtype=np.int64)
    by_version = {}
    robots = hands = 0
    for i, row in enumerate(log):
        with np.load(root/"trajectories"/f"{i+1:04}.npz", allow_pickle=False) as part:
            seat, roles, group, actions = (part[k] for k in ("seat", "roles", "group", "seat_actions"))
            g, scores = part["game"], part["scores"]
            version = int(part["history_hands"])
        expected_group, expected_roles, expected_version = layout(cfg, hands, seat)
        require(np.array_equal(roles, expected_roles) and np.array_equal(group, expected_group)
                and version == expected_version == row["history_hands"], "对手分配与计划不同")
        require(str(version) in snapshots and (not version or version < hands), "历史模型时序异常")
        r = np.arange(len(seat))
        require((roles[r, seat] == 0).all() and (actions >= 0).all()
                and np.array_equal(actions[r, seat], np.bincount(g, minlength=len(r))), "学习位记录错误")
        require(actions[roles > 0].sum() == row["robot_actions"]
                and actions[roles <= 0].sum() == row["decisions"], "对手决策计数不同")
        for j in range(3):
            positions[:, j] += np.bincount(roles[r, (seat+j+1) % 4]+1, minlength=8)
        for idx, key in enumerate(GROUPS):
            use = group == idx
            counts = dict(hands=int(use.sum()), learning=int(use[g].sum()),
                          net_sum=float((scores[r, seat][use]/6).sum()))
            require(counts == row["groups"][key], "分组统计不一致")
            for metric in counts:
                groups[key][metric] += counts[metric]
        by_version[str(version)] = by_version.get(str(version), 0)+row["groups"]["history"]["hands"]
        robots += row["robot_actions"]
        hands += len(seat)
        if (i+1) % 20 == 0 or hands == cfg["hands"]:
            snapshots[str(hands)] = sha(root/"snapshots"/f"{hands:06}.pt")
    require(snapshots == ck["snapshots"], "历史快照摘要不同")
    require(robots == data["total"]["robot_actions"] and (positions.sum(0) == hands).all(), "全局计数不同")
    if hands % 10 == 0:
        require([g["hands"] for g in groups.values()] == [hands*k//10 for k in (4, 3, 2, 1)], "桌数比例不同")
    return dict(groups=groups, history=by_version, positions=positions.tolist(), robot_actions=robots)


@torch.inference_mode()
def audit(parent, root):
    torch.set_num_threads(1)
    data = json.loads((root/"training.json").read_text())
    cfg, totals, log = data["config"], data["total"], data["rounds"]
    require(cfg == json.loads((root/"config.json").read_text()), "配置不同")
    require(cfg["parent_sha256"] == sha(parent) and cfg["point_scale"] == POINT_SCALE, "起点或单位不同")
    require(cfg["hands"] == totals["hands"] and totals["rounds"] == len(log), "训练未完成")
    ck = torch.load(root/"latest.pt", map_location="cpu", weights_only=True)
    require(ck["config"] == cfg and ck["log"] == log and ck["hands"] == cfg["hands"]
            and ck["next_wall"] == cfg["start"]+cfg["hands"], "断点不匹配")
    _, final = load(root/"model.pt")
    _, frozen = load(root/"snapshots"/f'{cfg["hands"]:06}.pt')
    for model in (final, frozen):
        require(model["ppo"] == cfg and model["trained_hands"] == cfg["hands"]
                and model["epoch"] == len(log), "导出进度不同")
        for k, v in model["weights"].items():
            require(torch.equal(v, ck["weights"][k]) and torch.isfinite(v).all(), "权重异常")
    hands = decisions = checked = no_choice = 0
    max_logp = max_value = max_return = 0.
    table = np.zeros((4, 4), dtype=np.int64)
    for i, r in enumerate(log):
        n = r["hands"]
        require(r["round"] == i+1 and r["start"] == cfg["start"]+hands, "轮次错位")
        with np.load(root/"trajectories"/f"{i+1:04}.npz", allow_pickle=False) as part:
            wall, seat, score, g, x, a, old, v, adv, ret = (
                part[k] for k in ("wall", "seat", "scores", "game", "obs", "action",
                                  "logp", "value", "adv", "returns"))
        require(np.array_equal(wall, np.arange(r["start"], r["start"]+n)), "牌墙重复或有缺口")
        require(np.array_equal(seat, (wall-cfg["start"]) % 16 // 4), "学习位错误")
        np.add.at(table, (seat, (wall-1) % 4), 1)
        require(score.shape == (n, 4) and (score.sum(1) == 0).all(), "净分不守恒")
        require(x.shape == (r["learning"], INPUT) and x.dtype == np.uint8
                and all(z.shape == (len(x),) for z in (g, a, old, v, adv, ret))
                and g.min() >= 0 and g.max() < n, "决策形状或桌号异常")
        relative_dealer = ((wall[g]-1-seat[g]) % 4)
        require((x[np.arange(len(g)), 680+8*relative_dealer] == 4).all(), "观测与学习座位不符")
        legal = x[:, STATE:].reshape(-1, MAX_ACTIONS, ACTION)[:, :, :10].sum(2)
        require(((legal == 0) | (legal == 4)).all() and ((legal > 0).sum(1) >= 2).all()
                and a.min() >= 0 and a.max() < MAX_ACTIONS
                and (legal[np.arange(len(a)), a] == 4).all(), "掩码或采样动作异常")
        require(np.isfinite([old, v, adv, ret]).all() and (old <= 0).all(), "概率、价值或回报异常")
        terminal = score[np.arange(n), seat]/(6*POINT_SCALE)
        expected = lambda_returns(g, v, terminal, cfg["lam"])
        max_return = max(max_return, abs(expected-ret).max().item(), abs(expected-v-adv).max().item())
        if i % 20 == 0:
            policy, _ = load(parent if i == 0 else root/"snapshots"/f"{hands:06}.pt")
            for start in range(0, len(x), 128):
                sl = slice(start, start+128)
                logits, value = policy(torch.from_numpy(x[sl]))
                actual = logits.log_softmax(1).numpy()[np.arange(len(logits)), a[sl]]
                max_logp = max(max_logp, abs(actual-old[sl]).max().item())
                max_value = max(max_value, abs(value.numpy()-v[sl]).max().item())
            checked += len(x)
        no_choice += n-len(np.unique(g))
        hands += n
        decisions += len(x)
    require(hands == cfg["hands"] and decisions == totals["learning"]
            and no_choice == totals["without_choice"], "统计不匹配")
    require(max_return < 1e-5 and max_logp < 1e-4 and max_value < 1e-4, "旧策略或回报不一致")
    return dict(hands=hands, learner_actions=decisions, without_choice=no_choice, seat_dealer=table.tolist(),
                pool=audit_pool(ck, root, data) if "pool" in cfg else None,
                checked_policy_actions=checked, max_logp_error=max_logp, max_value_error=max_value,
                max_return_error=max_return, model_sha256=sha(root/"model.pt"),
                trajectory_bytes=sum(path.stat().st_size for path in (root/"trajectories").glob("*.npz")))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("parent", type=Path)
    p.add_argument("root", type=Path)
    args = p.parse_args()
    result = audit(args.parent, args.root)
    dump(args.root/"audit.json", result)
    print(result)
