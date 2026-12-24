"""按合法动作打分，输入一个或一批同布局的决策。"""
import torch
from torch import nn
from bridge import SCHEMA, STATE, MAX_ACTIONS, ACTION, INPUT

# kind: discard, dan_gang(false/true), an_gang, jia_gang, chi, peng, dian_gang, hu, pass
POINT_SCALE = 240.0
ARCH = "residual-256-v1"


class Block(nn.Module):
    def __init__(self):
        super().__init__()
        self.layers = nn.Sequential(nn.LayerNorm(256), nn.Linear(256, 256),
                                    nn.SiLU(), nn.Linear(256, 256))

    def forward(self, x):
        return x + self.layers(x)


class Student(nn.Module):
    def __init__(self, aux):
        super().__init__()
        self.aux = aux
        self.trunk = nn.Sequential(nn.Linear(STATE, 256), *(Block() for _ in range(5)),
                                   nn.LayerNorm(256))
        self.context = nn.Linear(256, 96)
        self.actions = nn.Linear(ACTION + 4 if aux else 36, 96)
        self.score = nn.Sequential(nn.SiLU(), nn.Linear(96, 96), nn.SiLU(), nn.Linear(96, 1))
        self.value = nn.Sequential(nn.Linear(256, 64), nn.SiLU(), nn.Linear(64, 1))
        self.register_buffer("scale", torch.tensor(
            [4.] * 36 + [4., 4., 4., 32., 12., 4., 8., 32., 12., 16., 4., 4.]))

    def forward(self, rows):
        x = rows[:, :INPUT].float()
        h = self.trunk(x[:, :STATE] * 0.25)
        a = x[:, STATE:].reshape(-1, MAX_ACTIONS, ACTION)
        valid = a[:, :, :10].sum(-1) > 0
        if self.aux:
            # 每个动作相对本局面最好向听、进张、活听与固定番数的差值。
            dist = a[:, :, 37].masked_fill(~valid, 99.)
            sh = dist - dist.amin(1, keepdim=True)
            progress = a[:, :, 39:41]
            gaps = progress - progress.amax(1, keepdim=True)
            fan = a[:, :, 42]
            extra = torch.cat([sh.unsqueeze(-1), gaps / 4.,
                               (fan - fan.amax(1, keepdim=True)).unsqueeze(-1)], -1)
            a = torch.cat([a/self.scale, extra], -1)
        else:
            a = a[:, :, :36] * 0.25
        z = self.actions(a) + self.context(h).unsqueeze(1)
        logits = self.score(z).squeeze(-1).masked_fill(~valid, -1e6)
        return logits, self.value(h).squeeze(-1)


def load(path):
    checkpoint = torch.load(path, map_location="cpu", weights_only=True)
    if checkpoint["schema"] != SCHEMA or checkpoint["arch"] != ARCH:
        raise ValueError("模型版本不匹配")
    model = Student(checkpoint["aux"])
    model.load_state_dict(checkpoint["weights"])
    return model.eval(), checkpoint
