"""M13 以墙为单位重加权训练，再用另一批墙估计分差偏差与不确定性。"""
import time

import numpy as np
import torch

from bridge import dump
from general_collect import actions, categories
from general_fit import features, network, normalize, target
from ppo import sha
from reliable_collect import ARMS, dataset, parser, setup
from small_data import read, require

SPEC = dict(schema='m13-net-1', seeds=list(range(13001,13009)), epochs=8, batch=256, lr=.002,
            decay=.02, ridge=80., boot=48, penalty=1., scale=300., cal_seed=13091)


def observations(x,a,b,gap,facts,prior):
    """两组只看同一种局面信息。对手身份、采集来源、牌墙、结算、重复次数均不输入。"""
    z,scale,offset = features(x,a,b,gap,facts)
    rivals = x[:,688:712].reshape(-1,3,8)
    rivers = x[:,272:408].reshape(-1,4,34).sum(2)
    # 对手的开口、亮牌、舍牌和当前手牌张数均在行动前可见。
    extra = np.column_stack([(prior+offset.numpy())/scale.numpy(),
              rivals[:,:,1],rivals[:,:,2],rivals[:,:,7],rivers,
              x[:,544:680].reshape(-1,4,34).sum(2)])
    act = actions(x)
    j = np.arange(len(x))
    move = 10*act[j,a,:10].argmax(1)+act[j,b,:10].argmax(1)
    return (torch.cat([z,torch.tensor(extra,dtype=torch.float32)],dim=1),
            scale,offset,categories(act),move)


def inputs(d):
    return observations(d['obs'],d['ids'][:,4],d['ids'][:,5],d['gap'],d['facts'],d['prior'])


def weights(walls,seed):
    # 同一面墙上的各起点共享随机权重，不根据结果改变抽样概率。
    _,index = np.unique(walls,return_inverse=True)
    w = np.random.default_rng(seed).exponential(size=int(index.max())+1)[index]
    return w/w.mean()


def train(data,y,walls,spec=SPEC,weight_fn=weights):
    x,scale,offset,_,_ = data
    params = dict(mean=x.mean(0),sd=x.std(0,unbiased=False).clamp_min(.001),states=[])
    z = normalize(x,params)
    label = (torch.tensor(y,dtype=torch.float32)+offset)/scale
    for seed in spec['seeds']:
        torch.manual_seed(seed)
        w = torch.tensor(weight_fn(walls,seed),dtype=torch.float32)
        net = network(z.shape[1])
        opt = torch.optim.AdamW(net.parameters(),lr=spec['lr'],weight_decay=spec['decay'])
        for _ in range(spec['epochs']):
            for ix in torch.randperm(len(z)).split(spec['batch']):
                loss = (w[ix]*(net(z[ix]).flatten()-label[ix]).square()).mean()
                opt.zero_grad(set_to_none=True)
                loss.backward()
                opt.step()
        params['states'].append(net.state_dict())
    return params


@torch.inference_mode()
def raw_members(nets,p,data):
    x,scale,offset,_,_ = data
    z = normalize(x,p)
    return (torch.stack([net(z).flatten() for net in nets],dim=1)
            *scale[:,None]-offset[:,None]).numpy().astype(np.float64)


def members(p):
    out = []
    for state in p['states']:
        net = network(len(p['mean']))
        net.load_state_dict(state)
        out.append(net.eval())
    return out


def basis(data,raw):
    # 所有动作共用相同结构，按类型学习截距、斜率、分歧与动作对偏差。
    _,_,off,typ,move = data
    fam = np.eye(4)[typ]
    projected = (raw.mean(1)+off.numpy())/60
    scatter = raw.std(1,ddof=1)/30
    return np.column_stack([fam, fam*projected[:,None], fam*scatter[:,None], np.eye(100)[move]])


def calibrate(p,data,y,walls,spec=SPEC,weight_fn=weights):
    raw = raw_members(members(p),p,data)
    x = basis(data,raw)
    error = y-raw.mean(1)
    # 独立校准集拟合残差，岭回归在小样本组向无修正收缩。
    def solve(w):
        left = x.T*w
        return np.linalg.solve(left@x+spec['ridge']*np.eye(x.shape[1]),left@error)
    p['coef'] = solve(np.ones(len(y)))
    p['boots'] = np.stack([solve(weight_fn(walls,spec['cal_seed']+i))
                           for i in range(spec['boot'])],axis=1)
    for k in ('coef','boots'):
        p[k] = torch.from_numpy(p[k])
    return p


class Gate:
    def __init__(self,params):
        self.p = params
        self.nets = members(params)
        self.coef = params['coef'].numpy()
        self.boots = params['boots'].numpy()

    def predict(self,data):
        raw = raw_members(self.nets,self.p,data)
        mean = raw.mean(1)
        x = basis(data,raw)
        calibrated = mean+x@self.coef
        # 估值器间波动按校准后的局部斜率传播，再合并墙级校准系数波动。
        # 此处是改打保护量，不能解释成净分的置信区间。
        slope = 1+self.coef[4+data[3]]/60
        uncertainty = np.hypot(slope*raw.std(1,ddof=1),(x@self.boots).std(1,ddof=1))
        require(np.isfinite(calibrated).all() and np.isfinite(uncertainty).all(),'估值异常')
        return mean,calibrated,uncertainty

    def take(self,data):
        raw,est,u = self.predict(data)
        return est>SPEC['penalty']*u


def fit_arm(root,arm):
    train_set = dataset(root,arm,'train')
    cal_set = dataset(root,arm,'cal')
    a,c = train_set['ids'],cal_set['ids']
    require(not np.intersect1d(a[:,0],c[:,0]).size,'训练和校准墙重叠')
    t = time.monotonic()
    d = inputs(train_set)
    params = train(d,target(train_set),a[:,0])
    duration = time.monotonic()-t
    t = time.monotonic()
    p = calibrate(params,inputs(cal_set),target(cal_set),c[:,0])
    cal_time = time.monotonic()-t
    return p,dict(seconds=duration,cal_seconds=cal_time,features=d[0].shape[1],train=len(a),cal=len(c),
                  steps=SPEC['epochs']*len(SPEC['seeds'])*int(np.ceil(len(a)/SPEC['batch'])),
                  train_tables=np.bincount(a[:,10],minlength=4).tolist(),
                  sources=np.bincount(a[:,9],minlength=3).tolist(),
                  train_walls=len(np.unique(a[:,0])),cal_walls=len(np.unique(c[:,0])))


def hashes(root,arm):
    return {k:sha(root/arm/k/'done.json') for k in ('train','cal')}


def load_models(root):
    lock = read(root/'freeze.json')
    require(lock['design']==setup(root) and lock['spec']==SPEC,'冻结版本不一致')
    result = []
    for arm in ARMS:
        path = root/arm/'model.pt'
        require(sha(path)==lock[arm]['model'] and lock[arm]['sources_sha']==hashes(root,arm),
                '冻结来源或权重变化')
        obj = torch.load(path,map_location='cpu',weights_only=True)
        require(obj['arm']==arm and obj['spec']==SPEC and obj['design']==lock['design'],
                '模型元数据变化')
        result.append(Gate(obj['params']))
    return result


def run(root):
    torch.set_num_threads(1)
    require(not (root/'freeze.json').exists(),'已冻结，不能重选')
    record = dict(spec=SPEC,design=setup(root))
    for arm in ARMS:
        params,st = fit_arm(root,arm)
        path = root/arm/'model.pt'
        torch.save(dict(design=record['design'],arm=arm,params=params,spec=SPEC),path.with_suffix('.part'))
        path.with_suffix('.part').replace(path)
        record[arm] = dict(**st,model=sha(path),sources_sha=hashes(root,arm))
        print(arm,st,flush=True)
    for k in ('train','cal','steps','features'):
        require(record['pure'][k]==record['pool'][k],'训练预算不同')
    dump(root/'freeze.json',record)
    load_models(root)


if __name__=='__main__':
    run(parser().parse_args().root)
