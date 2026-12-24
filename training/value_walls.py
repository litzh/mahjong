"""M9 独立新墙。沿用 M8 的真实分叉，测试集仅在多个方案冻结后读取。"""
import time
from pathlib import Path

import numpy as np
import torch

from bridge import dump
from lai_collect import BOT, CHUNK, WIDTH, block, parser as lai_parser
from lai_data import validate
from lai_fit import load_lai
from model import load
from ppo import sha
from small_data import read,require
from small_fit import load_gate

WALLS = dict(dev=(100000001,8192),rare=(101000001,524288),
             rare_test=(102000001,196608),test=(103000001,12288))
REPEATS = 4
FUTURE = 104000001


def parser():
    p = lai_parser()
    p.add_argument('eight',type=Path)
    return p


def plan(parent,seven,eight):
    for k,(a,b) in WALLS.items():
        require(a>94000001 and b%WIDTH==0 and all(
            a+b<=c or c+d<=a for w,(c,d) in WALLS.items() if k!=w),"新墙范围重复")
    return dict(schema='value-v1',a=sha(parent),m7=sha(seven/'gate.pt'),m8=sha(eight/'gate.pt'),
                base=sha(eight/'design.json'),sources={k:sha(eight/k/'done.json')
                for k in ('train','dev')},ranges={k:list(v) for k,v in WALLS.items()},
                bot=BOT,future=FUTURE,repeats=REPEATS)


def setup(root,parent,seven,eight):
    torch.set_num_threads(1)
    a,_ = load(parent)
    m7 = load_gate(seven,parent)
    load_lai(eight,parent,seven)
    root.mkdir(parents=True,exist_ok=True)
    path = root/'design.json'
    design = plan(parent,seven,eight)
    if path.exists():
        require(read(path)==design,"M9 档案或权重变化")
    else:
        dump(path,design)
    return a,m7


def save(path,**data):
    tmp = path.with_suffix('.part')
    with tmp.open('wb') as f:
        np.savez_compressed(f,**data)
    tmp.replace(path)


def collect(root,parent,seven,eight,workers):
    a,m7 = setup(root,parent,seven,eight)
    for key in ('dev','test'):
        start,count = WALLS[key]
        folder = root/key
        folder.mkdir(exist_ok=True)
        total = 0.
        hashes = {}
        for i in range(0,count,CHUNK):
            path = folder/f'{i:05d}.npz'
            if not path.exists():
                t = time.monotonic()
                data = block(a,m7,key,start+i,CHUNK,workers)
                save(path,**data,seconds=time.monotonic()-t)
            hashes[path.name] = sha(path)
            with np.load(path) as z:
                total += float(z['seconds'])
            print(key,'sealed' if key=='test' else 'natural',i+CHUNK,count,round(total,1),flush=True)
        dump(folder/'done.json',dict(hashes=hashes,walls=count,workers=workers,seconds=total))


def frozen(root):
    lock = read(root/'freeze.json')
    require(lock['design']==sha(root/'design.json') and lock['gate']==sha(root/'gate.pt'),
            "M9 需要已冻结的方案及模型")
    return lock


def natural(root,key,a):
    require(key in ('dev','test'),"只允许自然牌墙")
    if key=='test':
        frozen(root)
    start,n = WALLS[key]
    stats = read(root/key/'done.json')
    chunks = []
    for i in range(0,n,CHUNK):
        path = root/key/f'{i:05d}.npz'
        require(stats['hashes'][path.name]==sha(path),"自然墙分片变化")
        with np.load(path) as z:
            d = {k:z[k] for k in ['ids','obs','extra','out','l2']}
        validate(d,start+i,CHUNK,key=='test',a)
        chunks.append(d)
    return {k:np.concatenate([d[k] for d in chunks]) for k in chunks[0]},stats


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=7)
    args=p.parse_args()
    collect(args.root,args.parent,args.seven,args.eight,args.workers)
