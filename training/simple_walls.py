"""M11 冻结规则与十万副自然场。分片原子写盘，重启逐个校验。"""
import argparse
from concurrent.futures import ProcessPoolExecutor,as_completed
from pathlib import Path
import time

import numpy as np
import torch

from bridge import dump
from lai_collect import BOT,BatchPolicy,block
from lai_data import validate
from model import load
from ppo import sha
from small_data import read,require
from small_fit import load_gate
from three_fit import load_three
from value_data import lai_count
from value_walls import save

START=150000001
WALLS=100000
PART=1024
WIDTH=256
MARGIN=.01
DRAWS=20000
SEED=2026122411
FUTURE=151000001
FIELDS=('ids','obs','extra','out','l2')


def parser():
    p=argparse.ArgumentParser()
    for k in ('root','parent','seven','ten'):
        p.add_argument(k,type=Path)
    return p


def spans(n=WALLS):
    return [(i,min(PART,n-i)) for i in range(0,n,PART)]


def plan(args):
    prior=read(args.ten/'design.json')
    require(START>140131072 and START+WALLS<=FUTURE and
            all(START>=i+n for i,n,*_ in [prior['natural'],*prior['groups'].values()]),
            "新墙范围异常")
    require(prior['a']==sha(args.parent) and prior['m7']==sha(args.seven/'gate.pt'),
            "M10 与当前基线不一致")
    load_three(args.ten)
    return dict(schema='simple-v1',parent=prior['a'],m7=prior['m7'],m10=sha(args.ten/'gate.pt'),
                start=START,walls=WALLS,part=PART,width=WIDTH,bot=BOT,
                rule='first eligible M8 turn only; gang if opening == current in (3,4); otherwise A; M7 active',
                future=FUTURE,repeats=32,groups=['start3','later3','from4','start4','later4'],
                split='own open meld count > 0 at decision',bootstrap=DRAWS,seed=SEED,
                primary='original walls M11 - M10, one-sided 95% lower > -margin',margin=MARGIN)


def setup(args,create=False):
    torch.set_num_threads(1)
    recipe=plan(args)
    root=args.root
    if create:
        (root/'natural').mkdir(parents=True,exist_ok=True)
        if not (root/'rule.json').exists():
            dump(root/'rule.json',recipe)
    require(read(root/'rule.json')==recipe,"M11 规则或权重变化")
    a,_=load(args.parent)
    return BatchPolicy(a),load_gate(args.seven,args.parent)


def rule(obs,k,g,extra,initial):
    # 运行时只需要 A 及 M7；M10 权重仅用于比较。
    if initial in (3,4) and lai_count(obs[None])[0]==initial:
        return False
    return bool(extra[-1]>0 or (extra[-1]==0 and k<g))


def files(root,i):
    base=root/'natural'/f'{i:06d}'
    return base.with_suffix('.npz'),base.with_suffix('.json')


def read_piece(root,i,n,model=None):
    path,meta=files(root,i)
    st=read(meta)
    require(st['rule']==sha(root/'rule.json') and st['hash']==sha(path)
            and st['start']==START+i and st['n']==n,"M11 分片签名或范围变化")
    with np.load(path) as z:
        d={k:z[k] for k in FIELDS}
    if model is not None:
        validate(d,START+i,n,True,model)
    return d,st


def init(args):
    global a,m7
    a,m7=setup(args)


def piece(root,i,n,workers):
    path,meta=files(root,i)
    if not meta.exists():
        t=time.monotonic()
        d=block(a,m7,'test',START+i,n,workers,width=WIDTH)
        validate(d,START+i,n,True,a)
        save(path,**d)
        st=dict(rule=sha(root/'rule.json'),hash=sha(path),start=START+i,n=n,
                seconds=time.monotonic()-t,workers=workers)
        dump(meta,st)
    else:
        _,st=read_piece(root,i,n,a)
    return meta.name,st


def collect(args):
    t=time.monotonic()
    setup(args,True)
    root=args.root
    old=0
    tasks=[]
    records={}
    require(args.jobs>0 and args.workers>0 and args.jobs*args.workers<=32,"并行数异常")
    for i,n in spans():
        _,meta=files(root,i)
        if meta.exists():
            _,st=read_piece(root,i,n)
            records[meta.name]=st
            old+=n
        else:
            tasks.append((i,n))
    print('M11',old,'resumed',len(tasks),'parts',args.jobs,args.workers,flush=True)
    done=old
    with ProcessPoolExecutor(max_workers=args.jobs,initializer=init,initargs=(args,)) as pool:
        futures=[pool.submit(piece,root,i,n,args.workers) for i,n in tasks]
        for f in as_completed(futures):
            name,st=f.result()
            records[name]=st
            done+=st['n']
            elapsed=time.monotonic()-t
            print(name,done,WALLS,round(elapsed,1),round((done-old)/elapsed,2),'walls/s',flush=True)
    require(done==WALLS and len(records)==len(spans()),"未跑满十万副")
    path=root/'done.json'
    if not path.exists():
        dump(path,dict(rule=sha(root/'rule.json'),records=records,walls=done,seconds=time.monotonic()-t,
                       resumed=old,jobs=args.jobs,workers=args.workers))
    else:
        require(read(path)['records']==records,"已结束批次记录变化")


if __name__=='__main__':
    p=parser()
    p.add_argument('--jobs',type=int,default=3)
    p.add_argument('--workers',type=int,default=4)
    collect(p.parse_args())
