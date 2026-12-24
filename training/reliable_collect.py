"""M13 在实际首次改打处截取完整牌局，两组按相同墙号、座位及配对数采样。"""
from concurrent.futures import ProcessPoolExecutor, as_completed
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import actions, categories, models, parser, proposals
from general_fit import load_pair
from lai_collect import score
from ppo import sha
from small_data import read, require
from value_walls import save

SPLITS = dict(smoke=(200000001,512),train=(201000001,32768),cal=(202000001,6144),
              probe=(203000001,4096),test=(204000001,12288),weak=(205000001,4096),
              mixed=(206000001,2048))
BOT,FUTURE,RANDOM = 207000001,208000001,209000001
ARMS = ['pure','pool']
TABLES = [[2,2,2],[1,1,1],[1,2,3],[0,0,0]]
WIDTH,QUOTA,REPS,PART = 256,192,4,512
COLUMNS = ['wall','seat','rev','type','base','alt','proposal','reps','small','source','table','step']
FIELDS = ['ids','obs','gap','facts','prior','out','screen']
# source 0 为 M12 首改，1 为其余可和机会，2 为随机抽取的普通决策。
GROUPS = ['first','hu','random']
THRESHOLD = 10
BINS = [0,10,20,40]


def setup(root,create=False):
    old = root.parent/'m12-01'
    prior = read(old/'freeze.json')
    require(prior['full']['margin']==THRESHOLD and prior['model']==sha(old/'model.pt')
            and prior['design']==sha(old/'design.json'),'基线或门槛变化')
    spans = sorted(SPLITS.values())
    require(spans[0][0]>190100000 and all(a+n<=b for (a,n),(b,_) in zip(spans,spans[1:]))
            and sum(spans[-1])<BOT<FUTURE<RANDOM,'墙号冲突')
    d = dict(schema='m13-v1',m12=sha(old/'freeze.json'),m12_model=prior['model'],
             splits={k:list(v) for k,v in SPLITS.items()},arms=ARMS,groups=GROUPS,columns=COLUMNS,
             tables=TABLES,pool=[4,2,1,1],reps=REPS,quota=QUOTA,width=WIDTH,part=PART,
             bot=BOT,future=FUTURE,sample=RANDOM,bins=BINS,draws=20000,
             primary='pool minus pure on weak, paired per wall; also compare both vs M12, M11',
             guard='report L2 differences and two-sided 95% intervals, no equivalence assumption',
             candidate='M12 top two proposal mechanism, first accepted move only, A thereafter',
             learning='fresh data, paired returns, bootstrap by wall, disjoint calibration walls')
    path = root/'design.json'
    if create:
        root.mkdir(exist_ok=True)
        if not path.exists():
            dump(path,d)
    require(d==read(path),'采样和对比方案变化')
    return sha(path)


def tools_for(root):
    setup(root)
    old = root.parent/'m12-01'
    return models(old),load_pair(old)[0]


def layout(start,count,arm,random_seed=RANDOM):
    # 每 16 墙轮完庄位 × 学习位；连续 8 轮分配同一组桌型签。
    require(count%128==0 and (start-1)%16==0 and arm in ARMS,'座次分块错误')
    seat = (np.arange(start,start+count)-1)//4%4
    table = np.zeros(count,int)
    if arm=='pool':
        # 每种庄位和学习位组合独立打乱八张桌型签，避免与墙号低位混淆。
        for j in range(0,count,128):
            rng = np.random.default_rng([random_seed,start+j,1])
            for i in range(16):
                table[j+i:j+128:16] = rng.permutation([0,0,0,0,1,1,2,3])
    roles = np.zeros((count,4),int)
    roles[np.arange(count)[:,None],(seat[:,None]+np.arange(1,4))%4] = np.array(TABLES)[table]
    return seat,table,roles.tolist()


def decisions(env,nets,prior,actors,x,logits,rows):
    """对候选打分，输入仅限目标座当前可见状态。返回的 rows 与原请求一一对应。"""
    typ = categories(actions(x[rows]))
    base = logits[rows].argmax(1)
    alt = np.full(len(rows),-1,int)
    facts = np.zeros((len(rows),25),np.int64)
    small = np.zeros(len(rows),int)
    proposal = np.full(len(rows),3,int)
    ordinary = np.flatnonzero(typ!=3)
    if len(ordinary):
        ix = rows[ordinary]
        alt[ordinary],proposal[ordinary] = proposals(nets,x[ix],logits[ix],base[ordinary])
    for j in np.flatnonzero(typ==3):
        t,s,_ = actors[rows[j]]
        require(actions(x)[rows[j],base[j],8]>0,'A 可和时未报和')
        opt = env.focal_hu(t,s)
        if opt:
            alt[j],facts[j],small[j] = opt
    valid = alt>=0
    r,a,b = rows[valid],base[valid],alt[valid]
    gap = logits[r,a]-logits[r,b]
    pred = prior.choices(x[r],a,b,gap,facts[valid]) if len(r) else np.empty(0)
    return r,a,b,gap,typ[valid],proposal[valid],facts[valid],small[valid],pred


def select(ids,start):
    # 先保留实战首改，再按预定配额留出两种探索。短缺时从另外一类补足。
    rng = np.random.default_rng([RANDOM,start,4])
    first,hu,other = [rng.permutation(np.flatnonzero(ids[:,9]==i)) for i in range(3)]
    take = min(len(first),QUOTA)
    n_hu = min(len(hu),max(QUOTA-take-len(other),min(64,QUOTA-take)))
    use = np.concatenate([first[:take],hu[:n_hu],other[:QUOTA-take-n_hu]])
    require(len(use)==QUOTA and len(np.unique(use))==QUOTA,'探索节点数量不足')
    return rng.permutation(use)


@torch.inference_mode()
def replay(env,nets,refs,ids,obs,future=FUTURE):
    branches = env.recall(refs.tolist(),future,REPS)
    buf,actors,_ = branches.frame()
    first = True
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        picks = nets[0](torch.from_numpy(x))[0].argmax(1).numpy()
        if first:
            table,seat,_ = np.array(actors).T
            group = table//(2*REPS)
            focus = seat==ids[group,1]
            np.testing.assert_array_equal(table[focus],np.arange(len(ids)*2*REPS))
            g = group[focus]
            np.testing.assert_array_equal(x[focus],obs[g])
            np.testing.assert_array_equal(picks[focus],ids[g,4])
            picks[focus] = ids[g,4+table[focus]%2]
            # 其他冻结 A 也会在同窗待决；其意图必须在每对中相同。
            for i in np.flatnonzero(~focus):
                if table[i]%2==0:
                    j = i + (table==table[i]).sum()
                    require(table[j]==table[i]+1 and seat[j]==seat[i] and picks[i]==picks[j],
                            '冻结对手同窗选择不一致')
            first = False
        buf,actors,_ = branches.step(picks.tolist())
    return np.array([score(r,ids[j//(2*REPS),1])[:6] for j,r in enumerate(branches.lai_results())]
                   ).reshape(len(ids),REPS,2,6)


@torch.inference_mode()
def sample(tools,start,arm,workers):
    nets,prior = tools
    seats,table,roles = layout(start,WIDTH,arm)
    env = native.Batch(start,WIDTH,workers,True,roles,BOT)
    buf,actors,_ = env.frame()
    step = np.zeros(WIDTH,int)
    first = np.zeros(WIDTH,int)
    # 按原墙预抽两个不同决策时刻，无需根据局长、最终输赢或他家暗手回选。
    rng = np.random.default_rng([RANDOM,start,2])
    early = rng.integers(1,5,WIDTH)
    late = rng.integers(5,15,WIDTH)
    records,obs,gaps,facts,values,refs = [],[],[],[],[],[]
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1)
        tab,who,_ = np.array(actors).T
        rows = np.flatnonzero(who==seats[tab])
        t0 = tab[rows]
        step[t0] += 1
        hu = actions(x[rows])[:,:,8].any(1)
        need = (first[t0]==0)|hu|(step[t0]==early[t0])|(step[t0]==late[t0])
        info = decisions(env,nets,prior,actors,x,logits,rows[need])
        for r,a,b,gap,k,proposal,f,small,v in zip(*info,strict=True):
            t,s,_ = actors[r]
            if first[t]==0 and v>THRESHOLD:
                source = 0
                first[t] = step[t]
            elif k==3:
                source = 1
            elif step[t] in (early[t],late[t]):
                source = 2
            else:
                continue
            ref,rev = env.remember(t,s)
            records.append([start+t,s,rev,k,a,b,proposal,REPS,small,source,table[t],step[t]])
            obs.append(x[r].copy())
            gaps.append(gap)
            facts.append(f)
            values.append(v)
            refs.append(ref)
        buf,actors,_ = env.step(picks.tolist())
    original = np.array([score(r,s)[:6] for r,s in zip(env.lai_results(),seats,strict=True)])
    raw = np.array(records,np.int64)
    use = select(raw,start)
    ids = raw[use]
    xx = np.array(obs)[use]
    rr = np.array(refs)[use]
    out = np.concatenate([replay(env,nets,rr[i:i+48],ids[i:i+48],xx[i:i+48])
                          for i in range(0,len(use),48)])
    return dict(ids=ids,obs=xx,gap=np.array(gaps)[use],facts=np.array(facts)[use],
                prior=np.array(values)[use],out=out,
                screen=np.column_stack([seats,table,step,first,original]))

def check(d,start,n,arm):
    ids,x,gap,f,prev,y,screen = [d[k] for k in FIELDS]
    m = n*QUOTA//WIDTH
    require(ids.shape==(m,12) and x.shape==(m,INPUT) and gap.shape==prev.shape==(m,)
            and f.shape==(m,25) and y.shape==(m,REPS,2,6) and screen.shape==(n,10),'样本维度错误')
    seat,table,_ = layout(start,n,arm)
    np.testing.assert_array_equal(screen[:,:2],np.column_stack([seat,table]))
    wall,s,rev,k,a,b,proposal,reps,small,source,t,step = ids.T
    ix = wall-start
    require(((ix>=0)&(ix<n)).all() and (s==seat[ix]).all() and (t==table[ix]).all()
            and (rev>=0).all() and len(np.unique(ids[:,[0,2]],axis=0))==m
            and (reps==REPS).all() and (step<=screen[ix,2]).all(),'原墙、座次或起点异常')
    act = actions(x)
    j = np.arange(m)
    require((a!=b).all() and (a>=0).all() and (b>=0).all() and act[j,a,:10].any(1).all()
            and act[j,b,:10].any(1).all() and (categories(act)==k).all()
            and np.isfinite(prev).all() and np.isfinite(gap).all() and (gap>=0).all(),
            '不合法候选或预测')
    hit = source==0
    require((prev[hit]>THRESHOLD).all() and (step[hit]==screen[ix[hit],3]).all()
            and np.isin(source,[0,1,2]).all() and (k[source==1]==3).all() and (k[source==2]!=3).all()
            and ((source!=0)==(step!=screen[ix,3])).all() and (f[k!=3]==0).all()
            and (small<=(k==3)).all() and ((proposal==3)==(k==3)).all(),'采样来源不符')
    np.testing.assert_array_equal(y[:,0,0],screen[ix,4:])
    require(np.isin(y[...,1:],[0,1]).all() and (y[...,2:5]<=y[...,1:2]).all(),'结算异常')


def pieces(split):
    start,n = SPLITS[split]
    require(n%PART==0,'分片长度错误')
    return [(start+i,PART) for i in range(0,n,PART)]


def load_part(root,arm,split,start,n,sig):
    path = root/arm/split/f'{start}.npz'
    m = read(path.with_suffix('.json'))
    require(m['design']==sig and m['arm']==arm and m['split']==split and m['start']==start
            and m['n']==n and sha(path)==m['hash'],'分片或来源变化')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in FIELDS}
    check(d,start,n,arm)
    return d,m


def dataset(root,arm,split):
    sig = setup(root)
    if split=='probe':
        lock = read(root/'freeze.json')
        require(lock['design']==sig and all(sha(root/k/'model.pt')==lock[k]['model'] for k in ARMS),
                '诊断数据仅供冻结后使用')
    st = read(root/arm/split/'done.json')
    require(st['design']==sig and st['n']==SPLITS[split][1],'训练未完成')
    blocks = []
    for start,n in pieces(split):
        d,m = load_part(root,arm,split,start,n,sig)
        require(st['parts'][str(start)]==m,'分片索引变化')
        blocks.append(d)
    return {k:np.concatenate([d[k] for d in blocks]) for k in FIELDS}


def init(root):
    global TOOLS
    TOOLS = tools_for(root)


def part(root,arm,split,start,n,workers,sig):
    path = root/arm/split/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return load_part(root,arm,split,start,n,sig)[1]
    t = time.monotonic()
    blocks = [sample(TOOLS,start+i,arm,workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([b[k] for b in blocks]) for k in FIELDS}
    check(d,start,n,arm)
    save(path,**d)
    meta = dict(design=sig,hash=sha(path),arm=arm,split=split,start=start,n=n,workers=workers,
                roots=len(d['ids']),pairs=len(d['ids'])*REPS,hits=int((d['screen'][:,3]>0).sum()),
                sources=np.bincount(d['ids'][:,9],minlength=3).tolist(),seconds=time.monotonic()-t)
    dump(path.with_suffix('.json'),meta)
    return meta


def run(args):
    root = args.root
    sig = setup(root,True)
    with ProcessPoolExecutor(args.jobs,initializer=init,initargs=(root,)) as pool:
        for split in args.splits:
            for arm in ARMS:
                folder = root/arm/split
                folder.mkdir(exist_ok=True,parents=True)
                t = time.monotonic()
                resumed = sum(n for start,n in pieces(split) if (folder/f'{start}.json').exists())
                futures = [pool.submit(part,root,arm,split,s,n,args.workers,sig) for s,n in pieces(split)]
                records = {}
                for job in as_completed(futures):
                    m = job.result()
                    records[str(m['start'])] = m
                    total = lambda k:sum(v[k] for v in records.values())
                    elapsed = time.monotonic()-t
                    print(split,arm,total('n'),total('roots'),total('pairs'),round(elapsed,1),
                          round((total('n')-resumed)/elapsed,2),flush=True)
                path = folder/'done.json'
                if not path.exists():
                    dump(path,dict(design=sig,n=total('n'),roots=total('roots'),pairs=total('pairs'),
                         hits=total('hits'),parts=records,jobs=args.jobs,resumed=resumed,seconds=elapsed))
                else:
                    require(read(path)['parts']==records,'分片变化')


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=['smoke','train','cal','probe'])
    run(p.parse_args())
