"""M10 对局范围、冻结和四座基准。分支只改变第一次合格留杠选择。"""
from pathlib import Path
import time

import numpy as np
import torch

from bridge import dump,native
from lai_collect import BOT,CHUNK,block
from lai_data import validate
from lai_fit import load_lai
from model import load
from ppo import sha
from small_data import read,require
from small_fit import load_gate
from value_fit import load_model
from value_walls import parser as old_parser,save

# 起始种子、筛选墙数、起手癞子数、每起点配对数。各组自然发牌，先筛后跑。
GROUPS=dict(train=(120000001,327680,3,16),dev1=(121000001,65536,3,16),
            dev2=(122000001,65536,3,16),dev3=(123000001,65536,3,16),
            three=(124000001,196608,3,16),four=(125000001,4194304,4,32))
NATURAL=(130000001,12288)
FUTURE=131000001
DEV=('dev1','dev2','dev3')
MARGINS=(0,3,6,12)
MIN_FOLD=12
MIN_TOTAL=60
BATCH=16
PART=64
SCHEMA='m10-v1'


def parser():
    p=old_parser()
    p.add_argument('nine',type=Path)
    return p


def plan(args):
    spans=sorted([v[:2] for v in GROUPS.values()]+[NATURAL,(FUTURE,1)])
    require(spans[0][0]>114194304 and all(i+n<=j for (i,n),(j,_) in zip(spans,spans[1:])),
            "M10 各数据范围重叠")
    require(NATURAL[1]%CHUNK==0 and all(r*2*BATCH<=1024 for _,_,_,r in GROUPS.values()),
            "M10 分片或桌数越界")
    return dict(schema=SCHEMA,a=sha(args.parent),m7=sha(args.seven/'gate.pt'),
                m8=sha(args.eight/'gate.pt'),m9=sha(args.nine/'gate.pt'),bot=BOT,future=FUTURE,
                natural=list(NATURAL),groups={k:list(v) for k,v in GROUPS.items()},
                batch=BATCH,part=PART,thresholds=list(MARGINS),min_fold=MIN_FOLD,min_total=MIN_TOTAL,
                decision='first M8 opportunity; equal opening and current count; M7 active',
                selection='ridge-1, at least 2/3 folds positive without top gain, positive pooled simultaneous lower bound or M7')


def setup(args):
    torch.set_num_threads(1)
    a,_=load(args.parent)
    seven=load_gate(args.seven,args.parent)
    load_lai(args.eight,args.parent,args.seven)
    load_model(args.nine)
    design=plan(args)
    previous=read(args.nine/'design.json')
    require(all(previous[k]==design[k] for k in ('a','m7','m8')),"M9 与当前基线不一致")
    root=args.root
    root.mkdir(parents=True,exist_ok=True)
    if (root/'design.json').exists():
        require(read(root/'design.json')==design,"M10 方案或基线变化")
    else:
        dump(root/'design.json',design)
    return a,seven


def frozen(root):
    lock=read(root/'freeze.json')
    require(lock['design']==sha(root/'design.json') and lock['gate']==sha(root/'gate.pt'),
            "M10 模型或方案变化")
    return lock


def opening(ids):
    return np.array([native.opening_lai(int(i),int(s)) for i,s in ids[...,:2].reshape(-1,2)],
                    dtype=np.uint8).reshape(ids.shape[:-1])


def collect(args):
    a,seven=setup(args)
    folder=args.root/'natural'
    folder.mkdir(exist_ok=True)
    start,count=NATURAL
    total=0.
    hashes={}
    for i in range(0,count,CHUNK):
        path=folder/f'{i:05d}.npz'
        if not path.exists():
            t=time.monotonic()
            d=block(a,seven,'test',start+i,CHUNK,args.workers)
            save(path,**d,seconds=time.monotonic()-t)
        hashes[path.name]=sha(path)
        with np.load(path) as z:
            total+=float(z['seconds'])
        print('sealed',i+CHUNK,count,round(total,1),flush=True)
    dump(folder/'done.json',dict(hashes=hashes,walls=count,workers=args.workers,seconds=total,
                                 design=sha(args.root/'design.json')))


def natural(root,a):
    lock=frozen(root)
    folder=root/'natural'
    st=read(folder/'done.json')
    start,n=NATURAL
    require(st['walls']==n and st['design']==lock['design'],"自然墙方案变化")
    parts=[]
    for i in range(0,n,CHUNK):
        path=folder/f'{i:05d}.npz'
        require(st['hashes'][path.name]==sha(path),"自然墙分片变化")
        with np.load(path) as z:
            d={k:z[k] for k in ('ids','obs','extra','out','l2')}
        validate(d,start+i,CHUNK,True,a)
        parts.append(d)
    return {k:np.concatenate([p[k] for p in parts]) for k in parts[0]},st


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=7)
    collect(p.parse_args())
