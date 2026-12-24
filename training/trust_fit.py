"""只重估残差与校准波动。保留 M15 对应成员网络及其归一化系数。"""
import time

import numpy as np
import torch

from bridge import dump
from general_fit import target
from ppo import sha
from reliable_eval import wait
from reliable_fit import Gate, calibrate, raw_members
from replay_fit import load as load15, samples, weights_on_union
from small_data import read, require
from trust_collect import (ARMS, BUDGET, CAL, MIX, ORIGINS, RANDOM, REPS, SPEC, SPLITS,
                           STUDIES, codes, dataset, parser, setup)
from value_walls import save

BASE = ('states','mean','sd')


def family(s):
    return 1 if s=='stress' else CAL.index(s)


def origin(frozen,s):
    reader,gates = frozen[family(s)]
    return reader,gates[0 if s=='stress' else 2]


def pools(d,s):
    ids = d['ids']
    return d['prev'],(ids[:,9]&(16 if s=='stress' else 8))!=0,ids[:,9]==0


def capacity(d,s):
    limits = [BUDGET]
    for j,m in enumerate(pools(d,s)):
        for t,u in enumerate(MIX):
            n = int((m&(d['ids'][:,10]==t)).sum())
            limits.append(n*(32 if j==2 else 8)//u)
    return min(limits)//64*64


def menus(d,s,budget):
    require(budget%64==0 and 0<budget<=capacity(d,s),'校准预算错误')
    ids = d['ids']
    masks = pools(d,s)
    sets = []
    for t,u in enumerate(MIX):
        size = budget*u//8
        prev,own,extra = [np.random.default_rng([RANDOM,family(s),j,t]).permutation(
            np.flatnonzero(m&(ids[:,10]==t))) for j,m in enumerate(masks)]
        sets.append(np.stack([prev[:size],own[:size],
                    np.concatenate([own[:3*size//4],extra[:size//4]])]))
    indices = np.concatenate(sets,axis=1)
    validate(d,s,budget,indices)
    return indices


def validate(d,s,budget,indices):
    ids = d['ids']
    prev,own,extra = pools(d,s)
    require(indices.shape==(3,budget) and all(len(np.unique(ix))==budget for ix in indices)
            and (ids[indices,7]==REPS).all(),'预算或重复起点有误')
    a,b,c = indices
    require(prev[a].all() and own[b].all() and (own[c]|extra[c]).all()
            and (b[np.isin(b,c)]==c[own[c]]).all()
            and int(extra[c].sum())==budget//4,'组间起点错误')
    for ix in indices:
        np.testing.assert_array_equal(np.bincount(ids[ix,10],minlength=4),np.array(MIX)*budget//8)
    np.testing.assert_array_equal(np.bincount(ids[c[extra[c]],10],minlength=4),np.array(MIX)*budget//32)
    np.testing.assert_array_equal(ids[a,10],ids[b,10])
    np.testing.assert_array_equal(ids[b,10],ids[c,10])


def stats(d,s,indices):
    ids = d['ids']
    move = codes(d['obs'],ids)
    result = {}
    for arm,ix in zip(ARMS,indices,strict=True):
        result[arm] = dict(n=len(ix),walls=len(np.unique(ids[ix,0])),pairs=len(ix)*REPS,
              tables=np.bincount(ids[ix,10],minlength=4).tolist(),small=int(ids[ix,8].sum()),
              moves=np.bincount(move[ix],minlength=100).tolist(),
              explore=int((ids[ix,9]==0).sum()),overlap=len(np.intersect1d(ix,indices[1])))
    return result


def refit(gate,data,y,walls,s,indices):
    # 同一校准墙在所有组中使用同一原始权重，即使一组未采用它。
    start,n = SPLITS[CAL[family(s)]]
    weights = weights_on_union(np.arange(start,start+n))
    saved = {k:gate.p[k].clone() for k in ('coef','boots')}
    spec = dict(SPEC,cal_seed=16100+100*family(s))
    outputs,times = {},{}
    small = tuple(v[:64] for v in data)
    ref = raw_members(gate.nets,gate.p,small)
    for arm,ix in zip(ARMS,indices,strict=True):
        t = time.monotonic()
        p = {k:gate.p[k] for k in BASE}
        calibrated = calibrate(p,tuple(v[ix] for v in data),y[ix],walls[ix],spec,weights)
        times[arm] = time.monotonic()-t
        check = Gate(calibrated)
        np.testing.assert_array_equal(ref,raw_members(check.nets,check.p,small))
        outputs[arm] = {k:calibrated[k] for k in saved}
    require(all(torch.equal(v,gate.p[k]) for k,v in saved.items()),'修改了旧校准器')
    return outputs,times


def load(root,frozen):
    lock = read(root/'freeze.json')
    require(lock['design']==setup(root) and lock['spec']==SPEC,'冻结记录变化')
    out = {}
    for s,src in zip(STUDIES,ORIGINS,strict=True):
        folder = root/s
        d = lock[s]
        require(d['from_model']==src and d['source']==sha(root/CAL[family(s)]/'done.json')
                and d['indices']==sha(folder/'indices.npz'),'校准数据变化')
        _,gate = origin(frozen,s)
        for arm in ARMS:
            path = folder/(arm+'.pt')
            require(sha(path)==d['models'][arm],'校准器权重变化')
            obj = torch.load(path,map_location='cpu',weights_only=True)
            require(obj['design']==lock['design'] and obj['source']==src and obj['arm']==arm and
                    set(obj['delta'])=={'coef','boots'},'校准器来源不符')
            out[arm+s] = Gate({**gate.p,**obj['delta']})
    return out


def run(root,follow):
    torch.set_num_threads(1)
    require(not (root/'freeze.json').exists(),'禁止覆盖冻结校准器')
    freeze = dict(design=setup(root),spec=SPEC)
    frozen = load15(root.parent/'m15-01')
    for key in CAL:
        wait(root,key,follow)
    t = time.monotonic()
    chunks = [dataset(root,key) for key in CAL]
    sizes = [capacity(chunks[family(s)],s) for s in STUDIES]
    budget = min(sizes)
    require(budget>0,'可用校准起点不足')
    freeze.update(budget=budget,capacities=sizes,read_seconds=time.monotonic()-t)
    for s,src in zip(STUDIES,ORIGINS,strict=True):
        t = time.monotonic()
        d = chunks[family(s)]
        folder = root/s
        folder.mkdir(exist_ok=True)
        indices = menus(d,s,budget)
        reader,gate = origin(frozen,s)
        data = samples(d,reader)
        y = target(d)
        rows = d['ids'][indices]
        save(folder/'indices.npz',indices=indices,ids=rows)
        meta = dict(from_model=src,source=sha(root/CAL[family(s)]/'done.json'),
                    indices=sha(folder/'indices.npz'),counts=stats(d,s,indices),
                    cal_seed=16100+100*family(s),prepare=time.monotonic()-t,models={})
        fitted,meta['seconds'] = refit(gate,data,y,d['ids'][:,0],s,indices)
        for arm,params in fitted.items():
            path = folder/(arm+'.pt')
            torch.save(dict(arm=arm,source=src,design=freeze['design'],delta=params),path.with_suffix('.part'))
            path.with_suffix('.part').replace(path)
            meta['models'][arm] = sha(path)
        freeze[s] = meta
        dump(folder/'fit.json',meta)
        print(s,budget,[(a,v['walls'],v['moves'][2],v['small']) for a,v in meta['counts'].items()],
              round(sum(meta['seconds'].values()),3),flush=True)
    dump(root/'freeze.json',freeze)
    load(root,frozen)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    run(args.root,args.follow)
