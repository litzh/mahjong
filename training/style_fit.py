"""M14 单独在公开对手行为上拟合桌型后验。两臂配对拟合，禁止将真实标签传入动作模型。"""
import time

import numpy as np
import torch
from torch import nn

from bridge import dump
from general_fit import normalize, target
from ppo import sha
from reliable_fit import Gate, calibrate, inputs, train
from small_data import read, require
from style_collect import (SEEDS, SPEC, TAGS, dataset, parser, public, setup)


def behavior(view):
    """按相对座分析已打出的牌和公开组合，当前手牌、摸牌牌面和被测者事件均未传入。"""
    v = view[:,:306].reshape(-1,3,3,34).astype(np.float32)
    river,groups,single = v[:,0],v[:,1],v[:,2]
    events = view[:,306:].reshape(-1,10,4)
    kind,seat,suit,rank = np.moveaxis(events,2,0)
    honor = river[:,:,27:].sum(2)
    suits = river[:,:,:27].reshape(-1,3,3,9)
    cuts = suits.sum(2)
    parts = [river.sum(2),honor,(river>1).sum(2),suits.sum(3).max(2),
             (groups>=3).sum(2),groups.sum(2),single.sum(2),
             (river*groups).sum(2),(river*(river.sum(1,keepdims=True)-river)).sum(2)]
    for ranks in ([0,8],[1,7],[2,6],[3,5],[4],[1,4,7]):
        parts.append(cuts[:,:,ranks].sum(2))
    discard = kind==2
    for j in (2,3,4):
        mask = seat==j
        parts.extend([(mask&(kind==t)).sum(1) for t in (1,2,3,4)])
        parts.extend([(mask&discard&(suit==4)).sum(1),
                      (mask&discard&(suit<4)&((rank==1)|(rank==9))).sum(1),
                      (mask&discard&(suit<4)&(rank>=3)&(rank<=7)).sum(1)])
    z = np.column_stack(parts)
    return torch.from_numpy(z.astype(np.float32))


def classifier(width):
    return nn.Sequential(nn.Linear(width,48),nn.SiLU(),nn.Linear(48,24),
                         nn.SiLU(),nn.Linear(24,4))


def config(seed):
    return dict(SPEC,seeds=[100*seed+i for i in range(1,SPEC['members']+1)],
                cal_seed=100*seed+30,style_seed=100*seed)


def learn_style(hist,spec):
    x = behavior(hist['views'])
    y = torch.from_numpy(hist['ids'][:,2].copy()).long()
    torch.manual_seed(spec['style_seed'])
    p = dict(mean=x.mean(0),sd=x.std(0,unbiased=False).clamp_min(.01))
    x = normalize(x,p)
    net = classifier(x.shape[1])
    opt = torch.optim.AdamW(net.parameters(),lr=spec['lr'],weight_decay=spec['decay'])
    for _ in range(spec['style_epochs']):
        for ix in torch.randperm(len(y)).split(512):
            loss = nn.functional.cross_entropy(net(x[ix]),y[ix])
            opt.zero_grad(set_to_none=True)
            loss.backward()
            opt.step()
    p['weights'] = net.state_dict()
    return p


class Reader:
    def __init__(self,p):
        self.p = p
        self.net = classifier(len(p['mean']))
        self.net.load_state_dict(p['weights'])
        self.net.eval()

    @torch.inference_mode()
    def predict(self,signals):
        return self.net(normalize(signals,self.p)).softmax(1).numpy()


def extend(data,old,prob):
    # 前两代的动作对预估与分歧两组共享。只有下方风格列在对照组置零。
    z,scale,off,kind,move = data
    old_value = (old[:,:,0]+off.numpy()[:,None])/scale.numpy()[:,None]
    common = np.column_stack([old_value,old[:,:,1]/scale.numpy()[:,None]])
    style = np.zeros((len(z),10),np.float32)
    if prob is not None:
        require(prob.shape==(len(z),4) and np.isfinite(prob).all() and
                np.allclose(prob.sum(1),1,atol=1e-5),'风格概率异常')
        style[:,:4] = prob
        style[:,4:8] = np.eye(4)[kind]*prob[:,1:2]
        style[:,8:] = old_value*prob[:,1:2]
    extra = torch.tensor(np.column_stack([common,style]),dtype=torch.float32)
    return torch.cat([z,extra],1),scale,off,kind,move


def features(d,reader):
    data = inputs(d)
    p = reader.predict(behavior(public(d['obs'])))
    return [extend(data,d['old'],q) for q in [None,p]]


def fit(hist,d,c,seed):
    spec = config(seed)
    start = time.monotonic()
    style = learn_style(hist,spec)
    reader = Reader(style)
    st = dict(style_seconds=time.monotonic()-start,history=len(hist['ids']),seed=seed,
              train=len(d['ids']),cal=len(c['ids']),config=spec,
              sources=np.bincount(d['ids'][:,9],minlength=6).tolist(),
              tables=np.bincount(d['ids'][:,10],minlength=4).tolist())
    start = time.monotonic()
    left,right = features(d,reader),features(c,reader)
    st['prepare_seconds'] = time.monotonic()-start
    result = dict(reader=style)
    for i,arm in enumerate(TAGS):
        t = time.monotonic()
        p = train(left[i],target(d),d['ids'][:,0],spec)
        seconds = time.monotonic()-t
        t = time.monotonic()
        result[arm] = calibrate(p,right[i],target(c),c['ids'][:,0],spec)
        st[arm] = dict(seconds=seconds,cal_seconds=time.monotonic()-t,
                       features=left[i][0].shape[1],steps=SPEC['members']*SPEC['epochs']*
                       int(np.ceil(len(d['ids'])/SPEC['batch'])))
    return result,st


def hashes(root,seed):
    return {k:sha(root/str(seed)/k/'done.json') for k in ['history','train','cal']}


def load(root):
    lock = read(root/'freeze.json')
    require(lock['design']==setup(root) and lock['spec']==SPEC,'冻结设置变化')
    result = []
    for seed in SEEDS:
        folder = root/str(seed)
        st = lock[str(seed)]
        require(st['sources_sha']==hashes(root,seed) and st['config']==config(seed),
                '训练来源或种子变化')
        models = []
        for name in ['reader',*TAGS]:
            path = folder/(name+'.pt')
            require(sha(path)==st['models'][name],'模型摘要变化')
            saved = torch.load(path,map_location='cpu',weights_only=True)
            require(saved['design']==lock['design'] and saved['name']==name and saved['seed']==seed,
                    '模型元数据变化')
            models.append((Reader if name=='reader' else Gate)(saved['params']))
        result.append(tuple(models))
    return result


def run(root):
    torch.set_num_threads(1)
    require(not (root/'freeze.json').exists(),'已冻结不能重选')
    lock = dict(design=setup(root),spec=SPEC)
    for seed in SEEDS:
        d = [dataset(root,f'{seed}/{k}') for k in ['history','train','cal']]
        result,st = fit(*d,seed)
        models = {}
        for name,p in result.items():
            path = root/str(seed)/(name+'.pt')
            torch.save(dict(design=lock['design'],seed=seed,name=name,params=p),path.with_suffix('.part'))
            path.with_suffix('.part').replace(path)
            models[name] = sha(path)
        lock[str(seed)] = dict(**st,models=models,sources_sha=hashes(root,seed))
        print(seed,st['sources'],st['style_seconds'],st['base'],st['style'],flush=True)
    dump(root/'freeze.json',lock)
    load(root)


if __name__=='__main__':
    run(parser().parse_args().root)
