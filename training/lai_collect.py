"""M8 真实牌墙上的四格实验。一次留癞决策与一次 M7 过小和按时序独立触发。"""
import argparse
from pathlib import Path
import time

import numpy as np
import torch

from bridge import ACTION, INPUT, MAX_ACTIONS, STATE, native, dump
from model import load
from ppo import sha
from small_data import read, require
from small_fit import load_gate

SPLITS = dict(smoke=(90000001,512), train=(91000001,65536), dev=(92000001,8192),
              test=(93000001,12288))
WIDTH = 128
CHUNK = 1024
BOT = 94000001
FIELDS = ['net6','hu','gold','big','flower','dealt_in','pass_rev']


class BatchPolicy:
    """独立单桌推理也走 A 的批量矩阵运算，避免仅一行时近似并列的动作换序。

    原始分支采集保留 load() 的原生批量行为。部署单桌和复核可显式用此适配器。
    """
    def __init__(self,model):
        self.model = model
        self.aux = model.aux

    def __call__(self,rows):
        if len(rows)!=1:
            return self.model(rows)
        logits,values = self.model(rows.repeat(2,1))
        return logits[:1],values[:1]


def plan(parent, seven):
    for name,(start,n) in SPLITS.items():
        require(start > 84000001 and n % WIDTH == 0 and all(
            start+n <= a or a+b <= start for k,(a,b) in SPLITS.items() if k!=name),
            "训练与评测牌墙冲突")
    return dict(schema='lai-v1', parent=sha(parent), seven=sha(seven/'gate.pt'),
                splits={k:list(v) for k,v in SPLITS.items()}, bot=BOT, width=WIDTH,
                chunk=CHUNK, fields=FIELDS, sides=['gang','keep'], m7=[False,True])


def score(result, s, passed=-1):
    scores, winner, gold, big, flower, payer = result
    require(sum(scores)==0 and (winner >= 0 or not (gold or big or flower)), "结算异常")
    hu = int(winner==s)
    return [scores[s], hu, hu*gold, hu*big, hu*flower, int(payer==s), passed]


def opportunities(x, picks, logits):
    act = x[:,STATE:].reshape(-1,MAX_ACTIONS,ACTION)
    count = (x[:,:34]*(x[:,102:136]>0)).sum(1)
    discards = act[:,:,0]>0
    gangs = (act[:,:,2]>0) & (act[:,:,17]>0)
    eligible = (count>=2) & ~act[:,:,8].any(1) & gangs.any(1) & discards.any(1)
    for row in np.flatnonzero(eligible):
        gang = int(gangs[row].argmax())
        keep = int(np.where(discards[row],logits[row],-np.inf).argmax())
        if picks[row] in (gang,keep):
            yield row,keep,gang


@torch.inference_mode()
def play(model, seven, start, seats, workers, policy=None, *, use_opening=False):
    """policy=None 同时保存两种首步。传入策略时只实际走选定路径，可关闭 seven。"""
    n = len(seats)
    roles = np.full((n,4),2,np.uint8)
    roles[np.arange(n),seats] = 0
    env = native.Batch(start,n,workers,model.aux,roles.tolist(),BOT)
    ids = np.full((n,7),-1,np.int64)  # wall,seat,rev,keep,gang,A是否留癞,M7已过
    ids[:,0],ids[:,1] = start+np.arange(n),seats
    obs = np.zeros((n,INPUT),np.uint8)
    extra = np.zeros((n,9),np.float32)
    # 0..n-1 为原桌，杠癞；新增的桌选择留癞。单路径模式根本不复制。
    origins = list(range(n))
    twin = {}
    before_pass = {}   # M7 决定过时保存立即和的真实终局（含可能的截和）
    passed = {}
    buf, actors, _ = env.frame()
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = model(torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1).tolist()
        act = x[:,STATE:].reshape(-1,MAX_ACTIONS,ACTION)
        if seven is not None:
            for row in np.flatnonzero(act[np.arange(len(picks)),picks,8]):
                t,s,_ = actors[row]
                if t in passed:
                    continue
                opt = env.small_option(t)
                if opt and seven(opt[2]):
                    rev,alt,_ = opt
                    if policy is None:
                        # 原本的和牌意向一定会结束对局，可能由另一家截和。
                        before_pass[t] = score((*env.immediate(t),False,False,-1),s)
                    passed[t] = rev
                    picks[row] = alt
        more = []
        for row,keep,gang in opportunities(x,picks,logits):
            t,s,_ = actors[row]
            if t>=n or ids[t,2]>=0:
                continue
            require(s==seats[t],"学习座位错位")
            if policy is None:
                j,rev,facts = env.fork_lai(t,keep,gang)
                require(j==len(origins),"副本牌桌顺序错误")
                origins.append(t)
                twin[t] = j
                if t in passed:
                    passed[j],before_pass[j] = passed[t],before_pass[t]
            else:
                rev,facts = env.lai_option(t,keep,gang)
            ids[t,2:] = [rev,keep,gang,int(picks[row]==keep),int(t in passed)]
            obs[t] = x[row]
            extra[t] = [*facts,logits[row,keep]-logits[row,gang]]
            if policy is None:
                picks[row] = gang
                more.append(keep)
            else:
                # M10 只传入本家发牌时已知的癞子数，不传牌墙种子。
                args = (native.opening_lai(int(start+t),int(s)),) if use_opening else ()
                picks[row] = keep if policy(obs[t],keep,gang,extra[t],*args) else gang
        buf,actors,_ = env.step(picks+more)
    results = env.lai_results()
    require(len(results)==len(origins),"缺少终局")
    out = np.zeros((n,2,2,len(FIELDS)),np.int64)
    for i,s in enumerate(seats):
        for side,t in enumerate((i,twin.get(i,i))):
            end = score(results[t],s,passed.get(t,-1))
            out[i,side,0] = before_pass.get(t,end)
            out[i,side,1] = end
    if policy is not None:
        return out[:,0,1]
    return dict(ids=ids,obs=obs,extra=extra,out=out)


def block(model,seven,split,start,n,workers,*,width=WIDTH):
    parts,ref = [],[]
    for offset in range(0,n,width):
        wall = start+offset
        count = min(width,n-offset)
        if split=='test':
            env = native.Batch(wall,count,workers,False,[[2]*4 for _ in range(count)],BOT)
            ref.append(np.array([[score(r,s) for s in range(4)] for r in env.lai_results()]))
            seats = [np.full(count,s) for s in range(4)]
        else:
            seats = [((wall-1+np.arange(count))//4)%4]
        batch = [play(model,seven,wall,s,workers) for s in seats]
        parts.append({k:np.stack([b[k] for b in batch],axis=1) for k in batch[0]})
    return dict(**{k:np.concatenate([p[k] for p in parts]) for k in parts[0]},
                l2=np.concatenate(ref) if ref else np.empty(0))


def run(root,parent,seven,splits,workers):
    torch.set_num_threads(1)
    model,_ = load(parent)
    gate = load_gate(seven,parent)
    design = plan(parent,seven)
    root.mkdir(parents=True,exist_ok=True)
    path = root/'design.json'
    if path.exists():
        require(read(path)==design,"已有方案不匹配")
    else:
        dump(path,design)
    for split in splits:
        folder = root/split
        folder.mkdir(exist_ok=True)
        start,count = SPLITS[split]
        total = 0.
        cases = 0
        hashes = {}
        for i in range(0,count,CHUNK):
            path = folder/f'{i:05d}.npz'
            n = min(CHUNK,count-i)
            if not path.exists():
                t = time.monotonic()
                data = block(model,gate,split,start+i,n,workers)
                tmp = path.with_suffix('.part')
                with tmp.open('wb') as f:
                    np.savez_compressed(f,**data,seconds=time.monotonic()-t)
                tmp.replace(path)
            hashes[path.name] = sha(path)
            with np.load(path) as z:
                total += float(z['seconds'])
                cases += int((z['ids'][:,:,2]>=0).sum())
            status = 'sealed' if split=='test' else f'{cases} opportunities'
            print(f'{split} {i+n}/{count} {status} {total:.1f}s {(i+n)/total:.1f} walls/s',flush=True)
        dump(folder/'done.json',dict(seconds=total,cases=cases,walls=count,workers=workers,hashes=hashes))


def parser():
    p = argparse.ArgumentParser()
    p.add_argument('root',type=Path)
    p.add_argument('parent',type=Path)
    p.add_argument('seven',type=Path)
    return p


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=SPLITS)
    p.add_argument('--workers',type=int,default=8)
    a = p.parse_args()
    run(a.root,a.parent,a.seven,a.splits,a.workers)
