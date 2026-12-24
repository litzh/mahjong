"""M12 同一套相对动作价值模型跨舍牌、响应、杠补和可和局面训练。"""
import time
import numpy as np
import torch
from torch import nn

from bridge import dump
from general_collect import (SPLITS, TYPES, actions, dataset, design, parser, setup)
from ppo import sha
from small_data import read, require

SEEDS = tuple(range(12001,12009))
EPOCHS = (2, 4, 8, 16)
SPEC = dict(schema='m12-pair-v1', seeds=list(SEEDS), epochs=list(EPOCHS), width=48, batch=256,
            lr=.002, decay=.02, select='minimum normalized dev RMSE, then max wall LCB on dev',
            blind='same architecture without projected win facts, no amount offset')


def target(d):
    """以起点为单位。一次原墙、三或七次余墙的净分差求平均。"""
    out = d['out']
    n = d['ids'][:,7]
    raw = (out[:,:,1,0]-out[:,:,0,0])/6.
    return (raw*(np.arange(raw.shape[1])<n[:,None])).sum(1)/n


def features(x, base, alt, gap, facts, visible=True):
    """只接收可见输入及候选。小和标志、墙号、动作来源与分支结果均不进网络。"""
    act = actions(x)
    rows = np.arange(len(x))
    main, other = [act[rows,p].astype(np.float32) for p in (base,alt)]
    rivals = x[:,688:712].reshape(-1,3,8)
    hand, pool = x[:,:34],x[:,34:68]
    lai, pi = x[:,102:136]>0,x[:,68:102]>0
    parts = [np.column_stack([x[:,680],x[:,681],x[:,687],x[:,712],x[:,713],x[:,714],
             rivals[:,:,1].max(1),rivals[:,:,1].sum(1),rivals[:,:,7].max(1),rivals[:,:,7].sum(1),
             (hand*lai).sum(1),(hand*pi).sum(1),(pool*lai).sum(1),(pool*pi).sum(1),
             pool.sum(1), np.log1p(gap)])]
    for a in (main,other):
        parts.extend([a[:,:10], a[:,15:20], a[:,36:]])
    parts.append(other[:,37:]-main[:,37:])
    scale = np.full(len(x),300.,np.float32)
    offset = np.zeros_like(scale)
    if visible:
        f = facts.astype(np.float32)
        # 把本座公开可计算的即时和额作为已知收益。缺失时按零偏置，
        # 无论是否截和，监督目标都还原为真实两支结算差。
        scale = np.maximum(scale,f[:,16])
        offset = np.maximum(f[:,0],0.)
        pool_n = np.maximum(f[:,10],1.)
        ratios = [f[:,0]<0,offset/scale,f[:,1]/pool_n]
        for j in (17,21):
            count = np.maximum(f[:,j],1.)
            ratios.extend([f[:,j]/pool_n, np.log1p(f[:,j]), f[:,j+1]/count,
                           f[:,j+2]/count, f[:,j+3]/count/scale])
        parts.extend([f, np.column_stack(ratios)])
    return tuple(torch.from_numpy(v.astype(np.float32,copy=False))
                 for v in (np.column_stack(parts),scale,offset))


def inputs(d, visible):
    return features(d['obs'],d['ids'][:,4],d['ids'][:,5],d['gap'],d['facts'],visible)


def network(width):
    return nn.Sequential(nn.Linear(width,48), nn.SiLU(), nn.Linear(48,32),
                         nn.SiLU(), nn.Linear(32,1))


def normalize(x,p):
    return ((x-p['mean'])/p['sd']).clamp(-6,6)


class Estimator:
    def __init__(self,p):
        self.p = p
        self.nets = []
        for weights in p.get('states',[]):
            model = network(len(p['mean']))
            model.load_state_dict(weights)
            self.nets.append(model.eval())

    @torch.inference_mode()
    def predict(self,values):
        x,scale,offset = values
        z = normalize(x,self.p)
        if self.nets:
            pred = torch.stack([m(z).flatten() for m in self.nets]).mean(0)
        else:
            pred = z @ self.p['coef'] + self.p['bias']
        answer = pred*scale-offset
        require(torch.isfinite(answer).all(), '动作估值非有限')
        return answer.numpy()

    def choices(self,x,a,b,gaps,facts):
        return self.predict(features(x,a,b,gaps,facts,self.p['visible']))

    def take(self,values):
        return self.predict(values)>self.p['margin']


def fit(values,y,visible,seeds=SEEDS,epochs=EPOCHS):
    x,scale,offset = values
    p = dict(visible=visible,mean=x.mean(0),sd=x.std(0,unbiased=False).clamp_min(.001))
    z = normalize(x,p)
    t = (torch.tensor(y,dtype=torch.float32)+offset)/scale
    bias = t.mean()
    coef = torch.linalg.solve(z.T@z+200*torch.eye(z.shape[1]), z.T@(t-bias))
    yield dict(**p,kind='ridge',coef=coef,bias=bias)
    snapshots = {e:[] for e in epochs}
    for seed in seeds:
        torch.manual_seed(seed)
        net = network(z.shape[1])
        opt = torch.optim.AdamW(net.parameters(),lr=SPEC['lr'],weight_decay=SPEC['decay'])
        for e in range(1,max(epochs)+1):
            for ix in torch.randperm(len(x)).split(SPEC['batch']):
                loss = (net(z[ix]).flatten()-t[ix]).square().mean()
                opt.zero_grad(set_to_none=True)
                loss.backward()
                opt.step()
            if e in snapshots:
                snapshots[e].append({k:v.clone() for k,v in net.state_dict().items()})
    for e, states in snapshots.items():
        yield dict(**p,kind=f'mlp-{e}',states=states)


def margin_scores(ids, pred, y, margins, start, walls):
    # 同墙多起点只贡献一行。这里评估开发样本上的选动作能力，不充当整副结果。
    values = []
    for m in margins:
        take = pred>m
        per_wall = np.bincount(ids[:,0]-start,weights=y*take,minlength=walls)
        require(len(per_wall)==walls, '开发墙越界')
        lower = per_wall.mean()-1.645*per_wall.std(ddof=1)/np.sqrt(walls)
        values.append(dict(margin=m,changes=int(take.sum()),gain=float(per_wall.mean()),
                           lower=float(lower),groups=np.bincount(ids[take,3],minlength=4).tolist()))
    return values


def choose(train,dev,visible,margins):
    t = time.monotonic()
    y,dy = target(train),target(dev)
    z,dz = inputs(train,visible),inputs(dev,visible)
    stats = {}
    best = None
    for p in fit(z,y,visible):
        pred = Estimator(p).predict(dz)
        error = pred-dy
        rmse = float(np.sqrt(np.mean((error/dz[1].numpy())**2)))
        stats[p['kind']] = dict(norm_rmse=rmse,rmse=float(np.sqrt(np.mean(error**2))))
        if best is None or rmse<stats[best['kind']]['norm_rmse']:
            best = p
    pred = Estimator(best).predict(dz)
    table = margin_scores(dev['ids'],pred,dy,margins,*SPLITS['dev'])
    selected = max(table,key=lambda v:(v['lower'],v['margin']))
    best['margin'] = selected['margin']
    return best,dict(kind=best['kind'],margin=best['margin'],scores=stats,thresholds=table,
                     seconds=time.monotonic()-t,features=z[0].shape[1])


def load_pair(root):
    lock = read(root/'freeze.json')
    path = root/'model.pt'
    require(lock['design']==setup(root) and lock['model']==sha(path) and lock['spec']==SPEC
            and all(sha(root/k/'done.json')==lock['hashes'][k] for k in ('train','dev')),
            '模型、采集或训练配置与冻结记录不符')
    saved = torch.load(path,map_location='cpu',weights_only=True)
    require(saved['design']==lock['design'] and saved['spec']==SPEC, '模型元数据不一致')
    for key in ['full','blind']:
        require(saved[key]['margin']==lock[key]['margin'] and saved[key]['kind']==lock[key]['kind']
                and saved[key]['visible']==(key=='full'), '选型不一致')
    return Estimator(saved['full']),Estimator(saved['blind'])


def run(root):
    torch.set_num_threads(1)
    require(not (root/'freeze.json').exists(), '模型已冻结，请使用新的实验目录')
    signature = setup(root)
    train,dev = [dataset(root,k) for k in ('train','dev')]
    hashes = {k:sha(root/k/'done.json') for k in ('train','dev')}
    margins = design(root)['margin']
    data = dict(design=signature,spec=SPEC)
    lock = dict(**data,hashes=hashes)
    for key,visible in [('full',True),('blind',False)]:
        data[key],lock[key] = choose(train,dev,visible,margins)
        print(key,lock[key],flush=True)
    path = root/'model.pt'
    torch.save(data,path.with_suffix('.part'))
    path.with_suffix('.part').replace(path)
    dump(root/'freeze.json',dict(**lock,model=sha(path)))
    for key,model in zip(('full','blind'),load_pair(root),strict=True):
        x = inputs(dev,data[key]['visible'])
        np.testing.assert_array_equal(model.predict(x),Estimator(data[key]).predict(x))


if __name__=='__main__':
    run(parser().parse_args().root)
