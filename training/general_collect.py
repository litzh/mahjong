"""M12 基于冻结 A 的原墙配对。对手固定为 L2，不读取 M7、M11。"""
import argparse
from concurrent.futures import ProcessPoolExecutor, as_completed
from pathlib import Path
import time

import numpy as np
import torch

from bridge import ACTION, INPUT, MAX_ACTIONS, STATE, dump, native
from lai_collect import BatchPolicy, score
from model import load
from ppo import sha
from small_data import read, require
from value_walls import save

SOURCES = ['m123-01/student/model.pt', 'm4-01/model.pt', 'm5-01/model.pt']
SPLITS = dict(smoke=(180000001, 320), train=(181000001, 51200), dev=(182000001, 10240),
              probe=(183000001, 5120), test=(184000001, 16384), weak=(185000001, 2048),
              mixed=(186000001, 2048))
BOT, FUTURE, SAMPLE = 187000001, 188000001, 189000001
TYPES = ['discard', 'response', 'other', 'hu']
COLUMNS = ['wall', 'seat', 'rev', 'type', 'base', 'alt', 'proposal', 'reps', 'small']
FIELDS = ['ids', 'obs', 'facts', 'gap', 'out', 'original']
WIDTH, PART, MAX = 80, 640, 8
# 非和牌每墙至多一处，按预先抽取的决策类别到达后逐次抽样。和牌独立保留。
PROBS = [.34, .60, .32]
TRAIN_FRACTION = .40


def parser():
    p = argparse.ArgumentParser()
    p.add_argument('root', type=Path)
    p.add_argument('--workers', type=int, default=4)
    p.add_argument('--jobs', type=int, default=3)
    return p


def design(root):
    spans = sorted(SPLITS.values())
    require(spans[0][0] > 170000100 and all(a+n <= b for (a,n),(b,_) in zip(spans,spans[1:]))
            and sum(spans[-1]) < BOT < FUTURE < SAMPLE, '数据范围冲突')
    return dict(schema='m12-v1', sources={p:sha(root.parent/p) for p in SOURCES},
                splits={k:list(v) for k,v in SPLITS.items()}, bot=BOT, future=FUTURE, sample=SAMPLE,
                columns=COLUMNS, types=TYPES, width=WIDTH, part=PART, fraction=TRAIN_FRACTION,
                probabilities=PROBS, strategy='A, both paths resume A; one deviation maximum',
                proposals='hu vs continue; B1+C1 consensus else A runner-up; train 20% uniform non-A',
                repetitions='4 pairs, 8 for 1/4 of close non-hu (gap <= 0.1)',
                primary='test M12 minus M11, all seats vs L2, paired bootstrap by wall',
                recovery='hu-only M12 minus A on eligible small hu, full-seat lower 95% CI > 0',
                margin=[0, 5, 10, 20, 40], draws=20000)


def setup(root, create=False):
    recipe = design(root)
    path = root/'design.json'
    if create:
        root.mkdir(exist_ok=True)
        if not path.exists():
            dump(path, recipe)
    require(read(path)==recipe, '模型或设计变化')
    return sha(path)


def models(root):
    torch.set_num_threads(1)
    setup(root)
    return [BatchPolicy(load(root.parent/p)[0]) for p in SOURCES]


def actions(x):
    return x[:, STATE:].reshape(-1, MAX_ACTIONS, ACTION)


def categories(act):
    kind = act[:, :, :10].any(1)
    return np.select([kind[:, 8], kind[:, 9], ~kind[:, 1:].any(1)], [3, 1, 0], default=2)


@torch.inference_mode()
def proposals(nets, x, logits, base):
    # 不接触版本号、墙号、隐藏状态和结算。与实战使用同一候选生成器。
    rows = torch.from_numpy(x)
    b, c = [net(rows)[0].argmax(1).numpy() for net in nets[1:]]
    second = logits.copy()
    second[np.arange(len(x)), base] = -np.inf
    consensus = (b == c) & (b != base)
    return np.where(consensus, b, second.argmax(1)), consensus.astype(int)


def check(d, start, count):
    ids, x, f, gap, out, original = [d[k] for k in FIELDS]
    n = len(ids)
    require(ids.shape==(n,9) and x.shape==(n,INPUT) and f.shape==(n,25)
            and gap.shape==(n,) and out.shape==(n,MAX,2,6) and original.shape==(count,6),
            '分片形状错误')
    wall, seat, rev, typ, a, b, src, reps, small = ids.T
    require(((wall>=start)&(wall<start+count)&(seat==(wall-1)//4%4)&(rev>=0)&(rev<1024)).all()
            and len(np.unique(ids[:,[0,2]],axis=0))==n, '座位或重复起点错误')
    act = actions(x)
    idx = np.arange(n)
    require((categories(act)==typ).all() and (a!=b).all() and (a>=0).all() and (b>=0).all()
            and act[idx,a,:10].any(1).all() and act[idx,b,:10].any(1).all()
            and np.isfinite(gap).all() and (gap>=0).all(), '候选动作错误')
    h = typ==3
    for mask in [h, ~h]:
        require(len(np.unique(wall[mask]))==mask.sum(), '重复采集同类机会')
    require((act[h,a[h],8]>0).all() and np.isin(small,[0,1]).all() and (small<=h).all()
            and (f[h,16]>0).all() and (f[~h]==0).all() and ((src==3)==h).all()
            and np.isin(src,[0,1,2,3]).all(), '和牌特征或候选来源错误')
    valid = np.arange(MAX)<reps[:,None]
    require(np.isin(reps,[4,8]).all() and (out[~valid]==0).all()
            and ((reps==4)|((gap<=.1)&~h)).all(), '重放数量异常')
    np.testing.assert_array_equal(out[:,0,0],original[wall-start])
    require(np.isin(out[...,1:],[0,1]).all() and (out[...,2:5]<=out[...,1:2]).all(), '结算异常')


@torch.inference_mode()
def sample(nets, start, count, workers, train):
    seats = (np.arange(start,start+count)-1)//4%4
    rng = np.random.default_rng([SAMPLE,start])
    target = rng.choice(4,count,p=[.34,.34,.32,0.])
    target[rng.random(count)>=TRAIN_FRACTION] = -1
    roles = np.full((count,4),2)
    roles[np.arange(count), seats] = 0
    env = native.Batch(start,count,workers,True,roles.tolist(),BOT)
    buf, actors, _ = env.frame()
    ids, obs, extra, gaps, refs = [], [], [], [], []
    total = count
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        base = logits.argmax(1)
        typ = categories(actions(x))
        cand, more = [], []
        for row,(t,s,n) in enumerate(actors):
            if t>=count:
                continue
            k = typ[row]
            if k==3:
                require(actions(x)[row,base[row],8]>0, '可和时 A 没有报和')
                opt = env.general_hu(t)
                if opt:
                    b, facts, small = opt
                    cand.append((row,b,3,facts,int(small)))
            elif target[t]==k and rng.random()<PROBS[k]:
                target[t] = -1
                cand.append((row,None,0,[0]*25,0))
        rows = [r for r,b,*_ in cand if b is None]
        if rows:
            alt, source = proposals(nets,x[rows],logits[rows],base[rows])
            nonhu = iter(zip(alt,source))
        for row,b,src,facts,small in cand:
            t,s,n = actors[row]
            a = int(base[row])
            if b is None:
                b,src = map(int,next(nonhu))
                if train and rng.random()<.2:
                    b = int(rng.integers(n-1))
                    b += int(b>=a)
                    src = 2
            gap = float(logits[row,a]-logits[row,b])
            reps = 8 if src!=3 and gap<=.1 and rng.random()<.25 else 4
            first,rev = env.repeat_pair(t,a,b,FUTURE,reps)
            require(first==total and s==seats[t] and a!=b, '分支顺序异常')
            total += 2*reps-1
            more.extend([b]+[a,b]*(reps-1))
            ids.append([start+t,s,rev,typ[row],a,b,src,reps,small])
            obs.append(x[row].copy())
            extra.append(facts)
            gaps.append(gap)
            refs.append([t,*range(first,total)])
        buf,actors,_ = env.step(base.tolist()+more)
    results = env.lai_results()
    require(total==len(results), '遗漏配对结果')
    out = np.zeros((len(ids),MAX,2,6),np.int64)
    for j,(row,group) in enumerate(zip(ids,refs,strict=True)):
        out[j,:row[7]] = np.array([score(results[t],row[1])[:6] for t in group]).reshape(-1,2,6)
    return dict(ids=np.array(ids,np.int64).reshape(-1,9), obs=np.array(obs,np.uint8).reshape(-1,INPUT),
                facts=np.array(extra,np.int64).reshape(-1,25), gap=np.array(gaps),out=out,
                original=np.array([score(results[t],s)[:6] for t,s in enumerate(seats)]))

def pieces(split):
    start,n = SPLITS[split]
    return [(start+i,min(PART,n-i)) for i in range(0,n,PART)]


def load_piece(root, split, start, n, recipe):
    path = root/split/f'{start}.npz'
    meta = read(path.with_suffix('.json'))
    require(meta['design']==recipe and meta['hash']==sha(path) and meta['start']==start
            and meta['n']==n, '样本校验失败')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in FIELDS}
    check(d,start,n)
    require(len(d['ids'])==meta['roots'] and d['ids'][:,7].sum()==meta['pairs'],'分支数量变化')
    return d,meta


def dataset(root, split):
    recipe = setup(root)
    if split == 'probe':
        lock = read(root/'freeze.json')
        require(lock['design']==recipe and lock['model']==sha(root/'model.pt'),
                '独立诊断必须在模型冻结后进行')
    record = read(root/split/'done.json')
    require(record['design']==recipe and record['walls']==SPLITS[split][1], '样本未完成')
    blocks = []
    for start,n in pieces(split):
        d,m = load_piece(root,split,start,n,recipe)
        require(record['parts'][str(start)]==m, '样本记录不一致')
        blocks.append(d)
    return {k:np.concatenate([d[k] for d in blocks]) for k in FIELDS}


def init(root):
    global NETS
    NETS = models(root)


def collect_part(root, split, start, n, workers, recipe):
    t = time.monotonic()
    path = root/split/f'{start}.npz'
    if not path.with_suffix('.json').exists():
        parts = [sample(NETS,start+i,min(WIDTH,n-i),workers,split=='train')
                 for i in range(0,n,WIDTH)]
        d = {k:np.concatenate([p[k] for p in parts]) for k in FIELDS}
        check(d,start,n)
        save(path,**d)
        meta = dict(design=recipe, hash=sha(path), start=start, n=n, workers=workers,
                    roots=len(d['ids']), pairs=int(d['ids'][:,7].sum()),
                    groups=np.bincount(d['ids'][:,3],minlength=4).tolist(),seconds=time.monotonic()-t)
        dump(path.with_suffix('.json'),meta)
        return meta
    return load_piece(root,split,start,n,recipe)[1]


def run(args):
    root = args.root
    recipe = setup(root,True)
    with ProcessPoolExecutor(args.jobs,initializer=init,initargs=(root,)) as pool:
        for split in args.splits:
            folder = root/split
            folder.mkdir(exist_ok=True)
            t = time.monotonic()
            resumed = sum(n for start,n in pieces(split) if (folder/f'{start}.json').exists())
            jobs = [pool.submit(collect_part,root,split,start,n,args.workers,recipe)
                    for start,n in pieces(split)]
            parts = {}
            for future in as_completed(jobs):
                m = future.result()
                parts[str(m['start'])] = m
                elapsed = time.monotonic()-t
                total = lambda k:sum(p[k] for p in parts.values())
                print(split,len(parts),total('n'),total('roots'),total('pairs'),round(elapsed,1),
                      round((total('n')-resumed)/elapsed,2),flush=True)
            require(total('n')==SPLITS[split][1], '采集数量不足')
            path = folder/'done.json'
            if path.exists():
                require(read(path)['parts']==parts, '样本变化')
            else:
                dump(path,dict(design=recipe,walls=total('n'),roots=total('roots'),pairs=total('pairs'),
                     resumed=resumed,seconds=elapsed,jobs=args.jobs,parts=parts))


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=['train','dev','smoke','probe'])
    run(p.parse_args())
