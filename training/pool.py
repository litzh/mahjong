"""M5 对手池。身份只用于选择执行器，观测和损失都不读取身份。"""
import hashlib
import numpy as np
import torch

from model import load

GROUPS = ("recent", "rules", "history", "weak")
# 错开奇偶轮的余数，连续 10 副的配额为 4 / 3 / 2 / 1，分配座位前再整轮打乱。
QUOTA = np.array([0, 1, 2, 3, 0, 1, 2, 0, 1, 0], dtype=np.uint8)
POOL = dict(version=1, bot_seed=23000001, quota=[4, 3, 2, 1], snapshot_every=20)


def layout(cfg, offset, seats):
    """负一为历史网络，零为当前网络（含学习位），正数交给 Rust 规则对手。"""
    if cfg["pool"] != POOL:
        raise ValueError("对手池版本不匹配")
    rng = np.random.default_rng([cfg["seed"], offset, POOL["version"]])
    n = len(seats)
    group = QUOTA[(offset+np.arange(n)) % len(QUOTA)]
    rng.shuffle(group)
    roles = np.zeros((n, 4), np.int8)
    for i, (kind, learner) in enumerate(zip(group, seats)):
        if kind == 0:
            continue
        if kind == 1:
            # 保证每桌 L2 和 L3 都存在，第三家等概率选一级，L3 四种风格等概率。
            other = [2, rng.integers(3, 7), 2 if rng.integers(2) else rng.integers(3, 7)]
        elif kind == 2:
            other = [-1, 2, rng.integers(3, 7)]
        else:
            other = [1, 1, 1]
        roles[i, (learner+np.arange(1, 4)) % 4] = rng.permutation(other)
    # 每轮共用一份随机历史权重。当前策略的轮次不在候选内，历史不足时用 A。
    versions = [0, *range(POOL["snapshot_every"], offset//cfg["per_round"], POOL["snapshot_every"])]
    version = int(rng.choice(versions))
    return group, roles, version*cfg["per_round"]


class Opponents:
    def __init__(self, parent, root, cfg, offset, seats, snapshots):
        self.group, self.roles, self.version = layout(cfg, offset, seats)
        if (self.roles[np.arange(len(seats)), seats] != 0).any():
            raise ValueError("对手池占用了学习位")
        path = root/"snapshots"/f"{self.version:06}.pt" if self.version else parent
        expected = snapshots[str(self.version)]
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError("历史权重已变更")
        self.history, meta = load(path)
        if self.version and (meta["trained_hands"] != self.version or meta["ppo"] != cfg):
            raise ValueError("历史权重与运行配置不一致")
        self.actions = np.zeros_like(self.roles, dtype=np.int32)

    def inputs(self, base, count):
        return np.maximum(self.roles[base:base+count], 0).tolist(), POOL["bot_seed"]

    def forward(self, policy, rows, ids, seats):
        roles = self.roles[ids, seats]
        if (roles > 0).any():
            raise ValueError("规则对手意外进入模型请求")
        np.add.at(self.actions, (ids, seats), 1)
        # 先批量计算当前策略，再只覆盖历史席位。学习位始终保留原输出。
        logits, value = policy(rows)
        other = np.flatnonzero(roles == -1)
        if len(other):
            ix = torch.from_numpy(other)
            logits[ix], value[ix] = self.history(rows[ix])
        return logits, value

    def record_robots(self, base, counts):
        end = base+len(counts)
        counts = np.asarray(counts, np.int32)
        if (counts[self.roles[base:end] <= 0] != 0).any():
            raise ValueError("模型座位被规则机器人代打")
        self.actions[base:end] += counts

    def finish(self, stats, extra, batch, net):
        learned = np.bincount(batch["game"], minlength=len(net))
        if not np.array_equal(self.actions[np.arange(len(net)), extra["seat"]], learned):
            raise ValueError("学习位记录数不一致")
        by_group = {}
        for i, name in enumerate(GROUPS):
            mask = self.group == i
            by_group[name] = dict(hands=int(mask.sum()), learning=int(learned[mask].sum()),
                                  net_sum=float(net[mask].sum()))
        robots = int(self.actions[self.roles > 0].sum())
        if int(self.actions.sum()) != stats["decisions"]+robots:
            raise ValueError("决策计数不一致")
        stats.update(groups=by_group, history_hands=self.version, robot_actions=robots)
        extra.update(group=self.group, roles=self.roles, seat_actions=self.actions,
                     history_hands=np.int64(self.version))
