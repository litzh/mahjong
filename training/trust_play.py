"""M16 新墙实战。共享同一冻结网络的原始预测，分别计算每个校准器的触发门槛。"""
import time

import numpy as np
import torch

import replay_play
from bridge import dump
from general_collect import actions
from ppo import sha
from reliable_fit import basis, observations, raw_members
from reliable_play import KEYS, estimates, play, reference
from replay_fit import features
from small_data import read, require
from style_fit import behavior, extend
from style_play import portion, validate as validate14
from trust_collect import (ARMS, BOARDS, BOT, FUTURE, NEW, ORIGINS, PROBE, SPEC, SPLITS, STUDIES,
                           execute, parser, pieces, public, setup)
from trust_fit import load
from value_walls import save

WIDTH = 64
CHOOSERS = [*replay_play.CHOOSERS,*NEW]
POLICIES = ['a','m7','m11',*CHOOSERS,'l2']


def plan(root):
    prev = root.parent/'m15-01'
    require(read(prev/'evaluation.json')==replay_play.plan(prev),'M15 对照变化')
    require(WIDTH*(4+len(CHOOSERS))<=2048,'分支数量越界')
    return dict(schema='m16-play-v1',design=setup(root),freeze=sha(root/'freeze.json'),
                m15=sha(prev/'evaluation.json'),policies=POLICIES,choosers=CHOOSERS,
                boards=BOARDS,width=WIDTH,bot=BOT,
                prediction='gain, spread, legacy metadata, alternative tile (1 pi, 2 lai)')


def tools_for(root):
    nets,prior,(old,prev),seven = replay_play.tools_for(root.parent/'m15-01')
    return nets,prior,(old,(prev,load(root,prev[1]))),seven


def variants(z,gate,others):
    raw = raw_members(gate.nets,gate.p,z)
    x = basis(z,raw)
    mean,sd = raw.mean(1),raw.std(1,ddof=1)
    for g in [gate,*others]:
        p = mean+x@g.coef
        slope = 1+g.coef[4+z[3]]/60
        u = np.hypot(slope*sd,(x@g.boots).std(1,ddof=1))
        require(np.isfinite(p).all() and np.isfinite(u).all(),'校准预测异常')
        yield p,u


def values(models,data,x,prior,orig=None):
    (parent,learned),fitted = models
    signals = behavior(public(x))
    out = {}
    for j,(reader,gates) in enumerate(learned):
        prob = reader.predict(signals)
        if orig is not None:
            _,p,u = parent[j][2].predict(extend(data,orig[:,1:3,:2],prob))
            out[replay_play.TEACHERS[j]] = np.column_stack([p,u,prob[:,1],prior])
        z = features(data,prob)
        for idx,gate in enumerate(gates):
            src = replay_play.NEW[j*3+idx]
            names = [src]
            if src in ORIGINS:
                names.extend(k+STUDIES[ORIGINS.index(src)] for k in ARMS)
            elif orig is None:
                continue
            results = variants(z,gate,[fitted[k] for k in names[1:]])
            for k,(p,u) in zip(names,results,strict=True):
                out[k] = np.column_stack([p,u,prob[:,1],prior])
    return out


def predict_probe(models,x,a,b,gap,facts,prior):
    data = observations(x,a,b,gap,facts,prior)
    out = values(models[1],data,x,prior)
    return np.stack([out[k][:,:2] for k in PROBE],axis=1)


def predict(models,x,a,b,gap,facts,prior):
    orig,take = estimates(models[0],x,a,b,gap,facts,prior)
    data = observations(x,a,b,gap,facts,prior)
    out = values(models[1],data,x,prior,orig)
    p = np.concatenate([orig[:,:3],np.stack([out[k] for k in CHOOSERS[3:]],axis=1)],axis=1)
    chosen = p[:,:,0]>SPEC['penalty']*p[:,:,1]
    chosen[:,:3] = take[:,:3]
    # 备选牌种只作事后分组，不参与门槛。
    a2 = actions(x)[np.arange(len(x)),b]
    p[:,:,3] = ((a2[:,16]>0).astype(int)+2*(a2[:,17]>0))[:,None]
    return p,chosen


def block(tools,start,n,opp,workers):
    seats = [play(tools,start,n,s,opp,workers,choosers=CHOOSERS,predict=predict,
                  bot=BOT,future=FUTURE) for s in range(4)]
    d = {k:np.stack([v[k] for v in seats],axis=1) for k in seats[0]}
    d['walls'] = np.arange(start,start+n)
    ref = reference(start,n,opp,workers,BOT)
    d['results'] = np.concatenate([d['results'],ref[:,:,None,:]],axis=2)
    return d


def validate(d,start,n,key):
    validate14(d,start,n,key,POLICIES,CHOOSERS)
    tile = d['pred'][...,3]
    require(np.isin(tile,[0,1,2]).all() and (tile[d['changes'][...,2]==2]>0).all(),
            '单张杠补牌种异常')


def results(root,key):
    require(read(root/'evaluation.json')==plan(root),'评测计划变化')
    sig = sha(root/'evaluation.json')
    st = read(root/key/'done.json')
    require(st['design']==sig and st['n']==SPLITS[key][1] and st['mode']=='play','评测未完成')
    blocks = []
    for start,n in pieces(key):
        d,m = portion(root,key,start,n,sig,validate)
        require(m==st['parts'][str(start)],'评测索引变化')
        blocks.append(d)
    return {k:np.concatenate([v[k] for v in blocks]) for k in KEYS}


def init(root):
    global TOOLS
    torch.set_num_threads(1)
    TOOLS = tools_for(root)


def part(root,key,start,n,workers,sig):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return portion(root,key,start,n,sig,validate)[1]
    t = time.monotonic()
    data = [block(TOOLS,start+i,min(WIDTH,n-i),BOARDS[key],workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([v[k] for v in data]) for k in KEYS}
    validate(d,start,n,key)
    save(path,**d)
    m = dict(design=sig,key=key,start=start,n=n,hash=sha(path),workers=workers,
             rows=4*n,seconds=time.monotonic()-t)
    dump(path.with_suffix('.json'),m)
    return m


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=BOARDS)
    args = p.parse_args()
    path = args.root/'evaluation.json'
    recipe = plan(args.root)
    if not path.exists():
        dump(path,recipe)
    require(read(path)==recipe,'评测计划不一致')
    execute(args,init,part,sha(path),'play',pieces)
