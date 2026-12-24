"""冻结 A，学习一次过小和相对立即和的条件期望分差。只读取 train / dev。"""
import argparse
from pathlib import Path
import time

import numpy as np
import torch
from torch import nn

from bridge import dump
from ppo import sha
from small_collect import FEATURES
from small_data import dataset, read, require

SEEDS = list(range(7101, 7109))
EPOCHS = (4, 8, 16, 32)
SCHEMA = 'small-v1'


def samples(data):
    mask = data['ids'][:,:,3] >= 0
    x = torch.tensor(data['x'][mask], dtype=torch.float32)
    y = torch.tensor((data['other'][mask,0]-data['base'][mask,0])/6.,dtype=torch.float32)
    return x,y


def design(x):
    # 只用决策前可见的 25 项。额外给出相对金顶的当前收益、按张均值和听张密度。
    gold = x[:,16]
    extra = [x[:,0]/gold, (x[:,1]-13).clamp_min(0)/x[:,10], x[:,9]/x[:,10]]
    for i in (17,21):
        count = x[:,i].clamp_min(1.)
        extra.extend((x[:,i]/x[:,10], torch.log1p(x[:,i]), x[:,i+1]/count,
                      x[:,i+3]/(count*gold)))
    return torch.cat([x,torch.stack(extra,dim=1)],dim=1)


def network(d):
    return nn.Sequential(nn.Linear(d,32), nn.SiLU(), nn.Linear(32,16),
                         nn.SiLU(), nn.Linear(16,1))


def normalized(x, params):
    return ((design(x)-params['mean'])/params['sd']).clamp(-5,5)


def fit(x, y):
    raw = design(x)
    params = dict(mean=raw.mean(0), sd=raw.std(0,unbiased=False).clamp_min(.001))
    z = normalized(x,params)
    # 可见和额作为已知偏置，学习其余部分。被截和时仍保留实际两支净分差。
    target = (y+x[:,0])/x[:,16]
    bias = target.mean()
    eye = torch.eye(z.shape[1])
    coef = torch.linalg.solve(z.T@z + 100*eye, z.T@(target-bias))
    yield dict(**params,kind='ridge',coef=coef,bias=bias)
    ensembles = {epoch:[] for epoch in EPOCHS}
    for seed in SEEDS:
        torch.manual_seed(seed)
        net = network(z.shape[1])
        opt = torch.optim.AdamW(net.parameters(),lr=.003,weight_decay=.02)
        for epoch in range(1,max(EPOCHS)+1):
            for ix in torch.randperm(len(z)).split(256):
                pred = net(z[ix]).flatten()
                loss = (pred-target[ix]).square().mean()
                opt.zero_grad(set_to_none=True)
                loss.backward()
                opt.step()
            if epoch in ensembles:
                ensembles[epoch].append({k:v.clone() for k,v in net.state_dict().items()})
    for e, states in ensembles.items():
        yield dict(**params,kind=f'mlp-{e}',states=states)


class Gate:
    def __init__(self, params):
        self.params = params
        self.nets = []
        for state in params.get('states', []):
            net = network(len(params['mean']))
            net.load_state_dict(state)
            self.nets.append(net.eval())

    @torch.inference_mode()
    def predict(self, x):
        z = normalized(x,self.params)
        if self.nets:
            score = torch.stack([net(z).flatten() for net in self.nets]).mean(0)
        else:
            score = z @ self.params['coef'] + self.params['bias']
        delta = score*x[:,16]-x[:,0]
        require(torch.isfinite(delta).all(), "异常预测")
        return delta

    def __call__(self, facts):
        return self.predict(torch.tensor([facts],dtype=torch.float32)).item() > 0


def load_gate(root, parent):
    lock = read(root/'freeze.json')
    require(sha(root/'gate.pt') == lock['model'] and sha(parent) == lock['parent']
            and sha(root/'design.json') == lock['design'], "冻结权重或方案变化")
    checkpoint = torch.load(root/'gate.pt',map_location='cpu',weights_only=True)
    require(checkpoint['features'] == FEATURES and checkpoint['schema'] == SCHEMA
            and checkpoint['parent'] == lock['parent'] and checkpoint['kind'] == lock['kind'],
            "模型或特征版本错误")
    return Gate(checkpoint)


def summarize(delta, y):
    take = delta > 0
    return dict(rmse=float((delta-y).square().mean().sqrt()), take=int(take.sum()),
                gain_per_case=float((take*y).mean()), mean_pred=float(delta.mean()),
                mean_label=float(y.mean()))


def fit_rule(x,y):
    # 仅按当前和额占参考金顶额比例设一个阈值。训练集上最大化净收益，可选一次都不过。
    ratio = x[:,0]/x[:,16]
    options = torch.cat([torch.zeros(1),ratio.unique(sorted=True)])
    gains = torch.stack([y[ratio<=r].sum() for r in options])
    return float(options[gains.argmax()])


def run(root, parent):
    torch.set_num_threads(1)
    if (root/'freeze.json').exists():
        raise ValueError("此目录已冻结，重复实验请用新目录")
    train, train_stats = dataset(root,'train',parent)
    dev, dev_stats = dataset(root,'dev',parent)
    x, y = samples(train)
    dx, dy = samples(dev)
    start = time.monotonic()
    candidates = list(fit(x,y))
    scores = {p['kind']: summarize(Gate(p).predict(dx),dy) for p in candidates}
    best = min(candidates,key=lambda p:scores[p['kind']]['rmse'])
    ratio_cut = fit_rule(x,y)
    best.update(parent=sha(parent),schema=SCHEMA,features=FEATURES,ratio_cut=ratio_cut)
    path = root/'gate.pt'
    torch.save(best, path)
    lock = dict(schema=SCHEMA,kind=best['kind'],model=sha(path),parent=sha(parent),
                design=sha(root/'design.json'),train=train_stats,dev=dev_stats,
                seconds=time.monotonic()-start,seeds=SEEDS,threshold=0,
                ratio_cut=ratio_cut,scores=scores)
    dump(root/'freeze.json',lock)
    loaded = load_gate(root,parent)
    torch.testing.assert_close(loaded.predict(dx), Gate(best).predict(dx),rtol=0,atol=0)
    print({k:v for k,v in lock.items() if k not in ('train','dev')})
    print('train / dev',len(x),len(dx))


if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('root',type=Path)
    p.add_argument('parent',type=Path)
    args = p.parse_args()
    run(args.root,args.parent)
