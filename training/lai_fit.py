"""只用关闭 M7 时的真实配对学习留癞相对立即杠补的期望分差。"""
import time
import numpy as np
import torch

from bridge import ACTION, MAX_ACTIONS, STATE, dump
from lai_collect import parser
from lai_data import dataset, opportunities, pair_delta
from model import load
from ppo import sha
from small_data import read, require
from small_fit import network

SEEDS = list(range(8101,8109))
EPOCHS = (2,4,8,16)
SCHEMA = 'lai-gate-v1'


def features(x, keep, gang, extra):
    # 完整观测含手牌和最近公开事件。网络只使用以下牌效、局势及动作比较指标。
    x = x.astype(np.float32)
    hand, unseen = x[:,:34],x[:,34:68]
    pi,lai = x[:,68:102]>0,x[:,102:136]>0
    opponents = x[:,688:712].reshape(-1,3,8)
    act = x[:,STATE:].reshape(-1,MAX_ACTIONS,ACTION)
    k = act[np.arange(len(x)),keep]
    g = act[np.arange(len(x)),gang]
    # 将癞或风癞的结算倍数与同手牌里的开口变化无关，按此换算学习尺度。
    bonus = (g[:,13]>0)|(g[:,15]>0)
    scale = np.where(bonus,600.,300.).astype(np.float32)
    wall,cap,self_live,self_gold,_,live,gold,_,gap = extra.T
    pool = unseen.sum(1)
    progress = k[:,39]-g[:,39]
    sh = k[:,37]-g[:,37]
    sp = k[:,38]-g[:,38]
    opening = x[:,681]
    values = dict(
        replacement=live, gold=gold, replacement_rate=live/pool,
        keep_wait=self_live, keep_gold=self_gold, keep_all=k[:,40],
        gang_wait=g[:,40], opened=opening, closed=opening==0,
        has_wait=live>0, shanten=g[:,37]-1, sh_gap=sh, special_gap=sp,
        progress=progress, positive_progress=np.maximum(progress,0),
        keep_advance=k[:,39], gang_advance=g[:,39], gang_improve=g[:,43],
        special=g[:,38]-1, keep_dist=k[:,37]-1, keep_special=k[:,38]-1,
        keep_types=k[:,45], gang_types=g[:,45],
        lai=(hand*lai).sum(1), pi=(hand*pi).sum(1),
        lai_left=(unseen*lai).sum(1), pi_left=(unseen*pi).sum(1),
        wall=wall, unseen=pool, public_fan=x[:,687], multiplier=cap/scale,
        own_dealer=x[:,680], lai_bonus=bonus, single=x[:,544:578].sum(1),
        opp_fan=opponents[:,:,7].sum(1), opp_max_fan=opponents[:,:,7].max(1),
        opp_open=opponents[:,:,1].sum(1), opp_max_open=opponents[:,:,1].max(1),
        discard_unseen=k[:,18], discard_jiang=k[:,15], discard_wind=k[:,13],
        discard_copies=k[:,23], discard_drawn=k[:,19], missed=x[:,713], pending=x[:,714],
        a_gap=np.clip(gap,-20,20), a_hold=(gap>0)|((gap==0)&(keep<gang)),
        immediate=live*cap/(pool*scale))
    require((pool>0).all() and np.isfinite(extra).all(),"特征异常")
    return torch.from_numpy(np.column_stack(list(values.values())).astype(np.float32)),torch.from_numpy(scale),list(values)


def samples(d,mask):
    ids = d['ids'][mask]
    return features(d['obs'][mask],ids[:,3],ids[:,4],d['extra'][mask])


def normalize(x,p):
    return ((x-p['mean'])/p['sd']).clamp(-5,5)


def fit(x,scale,names,y):
    params = dict(mean=x.mean(0),sd=x.std(0,unbiased=False).clamp_min(.001),features=names)
    z = normalize(x,params)
    target = y/scale
    bias = target.mean()
    # 对稀少机会保持收缩，避免用个别高额结算拟合行动偏好。
    for strength in (.1,1.,5.):
        mat = z.T@z + len(x)*strength*torch.eye(z.shape[1])
        coef = torch.linalg.solve(mat,z.T@(target-bias))
        yield dict(**params,kind=f'ridge-{strength}',coef=coef,bias=bias)
    ensembles = {e:[] for e in EPOCHS}
    for seed in SEEDS:
        torch.manual_seed(seed)
        net = network(z.shape[1])
        opt = torch.optim.AdamW(net.parameters(),lr=.002,weight_decay=.02)
        for ep in range(1,max(EPOCHS)+1):
            for ix in torch.randperm(len(z)).split(256):
                pred = net(z[ix]).flatten()
                loss = (pred-target[ix]).square().mean()
                opt.zero_grad(set_to_none=True)
                loss.backward()
                opt.step()
            if ep in ensembles:
                ensembles[ep].append({k:v.clone() for k,v in net.state_dict().items()})
    for ep,states in ensembles.items():
        yield dict(**params,kind=f'mlp-{ep}',states=states)


class Gate:
    def __init__(self,params):
        self.params = params
        self.nets = []
        for state in params.get('states',[]):
            net = network(len(params['mean']))
            net.load_state_dict(state)
            self.nets.append(net.eval())

    @torch.inference_mode()
    def predict(self,x,scale,names):
        require(names==self.params['features'],"M8 输入版本不符")
        z = normalize(x,self.params)
        if self.nets:
            y = torch.stack([net(z).flatten() for net in self.nets]).mean(0)
        else:
            y = z @ self.params['coef'] + self.params['bias']
        require(torch.isfinite(y).all(),"预测分差非有限")
        return (y*scale).numpy()

    def __call__(self,obs,keep,gang,extra):
        x = features(obs[None],np.array([keep]),np.array([gang]),extra[None])
        return bool(self.predict(*x)[0]>0)


def load_lai(root,parent,seven):
    lock = read(root/'freeze.json')
    require(sha(root/'gate.pt')==lock['gate'] and sha(parent)==lock['parent']
            and sha(seven/'gate.pt')==lock['seven'] and sha(root/'design.json')==lock['design'],
            "模型、基线或方案变化")
    params = torch.load(root/'gate.pt',weights_only=True,map_location='cpu')
    require(all(params[k]==lock[k] for k in ['kind','parent','seven','design','schema','threshold'])
            and params['schema']==SCHEMA and params['threshold']==0,"M8 冻结配置错误")
    return Gate(params)


def run(root,parent,seven):
    torch.set_num_threads(1)
    require(not (root/'freeze.json').exists(),"已有冻结结果，请使用新目录复跑")
    a,_ = load(parent)
    train,st = dataset(root,'train',parent,seven,a)
    dev,sd = dataset(root,'dev',parent,seven,a)
    tr,va = opportunities(train),opportunities(dev)
    tx = samples(train,tr)
    dx = samples(dev,va)
    y = torch.tensor(pair_delta(train)[tr],dtype=torch.float32)
    dy = pair_delta(dev)[va]
    base = dev['ids'][va,5]
    start = time.monotonic()
    candidates = list(fit(*tx,y))
    scores = {}
    for p in candidates:
        pred = Gate(p).predict(*dx)
        action = pred>0
        scores[p['kind']] = dict(rmse=float(np.sqrt(np.mean((pred-dy)**2))),
                                 keep=int(action.sum()),changed=int((action!=base).sum()),
                                 gain_per_case=float(((action-base)*dy).mean()))
    best = min(candidates,key=lambda p:scores[p['kind']]['rmse'])
    meta = dict(schema=SCHEMA,kind=best['kind'],threshold=0,parent=sha(parent),
                seven=sha(seven/'gate.pt'),design=sha(root/'design.json'))
    path = root/'gate.pt'
    torch.save(dict(**best,**{k:v for k,v in meta.items() if k!='kind'}),path)
    lock = dict(**meta,gate=sha(path),seeds=SEEDS,train=st,dev=sd,scores=scores,
                train_cases=int(tr.sum()),dev_cases=int(va.sum()),seconds=time.monotonic()-start)
    dump(root/'freeze.json',lock)
    np.testing.assert_array_equal(load_lai(root,parent,seven).predict(*dx),Gate(best).predict(*dx))
    print({k:v for k,v in lock.items() if k not in ('train','dev')},flush=True)


if __name__=='__main__':
    args = parser().parse_args()
    run(args.root,args.parent,args.seven)
