"""M14 各自截取 M13 两个冻结策略的首改，共同决定只重放一次。"""
from concurrent.futures import ProcessPoolExecutor, as_completed
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import actions, categories, parser
from lai_collect import score
from ppo import sha
from reliable_collect import (TABLES, WIDTH, PART, REPS, COLUMNS, decisions, layout,
                              replay, setup as setup13, tools_for)
from reliable_fit import load_models
from reliable_play import estimates
from small_data import read, require
from value_walls import save

SEEDS = [141,142,143]
SPLITS = dict(smoke=(220000001,512))
for i,seed in enumerate(SEEDS):
    for j,(split,n) in enumerate([('history',4096),('train',16384),('cal',3072)]):
        SPLITS[f'{seed}/{split}'] = (221000001+i*3000000+j*1000000,n)
SPLITS.update(probe=(230000001,4096),test=(231000001,12288),weak=(232000001,4096),
              mixed=(233000001,2048))
BOT,FUTURE,RANDOM = 234000001,235000001,236000001
TRAIN = [s for s in SPLITS if '/' in s]
BOARDS = dict(test=[2,2,2],weak=[1,1,1],mixed=[1,2,3])
TAGS = ['base','style']
DRAW = 20000
GROUPS = ['unused','m13a','m13b','both','other_hu','random']
COLS = ['ids','obs','gap','facts','prior','old','out','screen']
SPEC = dict(seeds=SEEDS,arms=TAGS,members=8,epochs=8,style_epochs=10,
            batch=256,ridge=80,boot=48,penalty=1.,lr=.002,decay=.02)


def setup(root,create=False):
    prev = root.parent/'m13-01'
    sig = setup13(prev)
    lock = read(prev/'freeze.json')
    require(lock['design']==sig and all(lock[k]['model']==sha(prev/k/'model.pt')
            for k in ('pure','pool')),'M13 来源不一致')
    spans = sorted(SPLITS.values())
    require(spans[0][0]>210100000 and all(s+n<=v for (s,n),(v,_) in zip(spans,spans[1:]))
            and sum(spans[-1])<BOT<FUTURE<RANDOM,'墙号交叠')
    plan = dict(schema='m14-v1',m13=sha(prev/'freeze.json'),spec=SPEC,
                splits={k:list(v) for k,v in SPLITS.items()},columns=COLUMNS,sources=GROUPS,
                tables=TABLES,pool=[4,2,1,1],boards=BOARDS,bot=BOT,future=FUTURE,sample=RANDOM,
                reps=REPS,width=WIDTH,part=PART,draws=DRAW,
                selection='all firsts on A, dedupe both; up to 64 extra hu, fill to 256 with random',
                style='visible opponents rivers, melds, single tiles and recent actions; table posterior',
                controls='same data, seeds, old forecasts, zeroed style channels vs predicted channels',
                primary='mean of three policies, paired by wall. L2 vs M13-B, weak vs M13-B',
                guards='also L2 vs M13-A, and style minus control by seed; no equivalence claim',
                policy='first alternative with calibrated gain above spread; A thereafter')
    path = root/'design.json'
    if create:
        root.mkdir(exist_ok=True,parents=True)
        if not path.exists():
            dump(path,plan)
    require(read(path)==plan,'M14 设计变化')
    return sha(path)


def engines(root):
    setup(root)
    prev = root.parent/'m13-01'
    return *tools_for(prev),load_models(prev)


def public(x):
    """去掉本家与摸牌内容。三家牌河、副露、单张杠、最近十个公开动作。"""
    pieces = [x[:,i+34:i+136] for i in (272,408,544)]
    recent = x[:,728:768].reshape(-1,10,4).copy()
    recent[recent[:,:,1]<2] = 0
    recent[recent[:,:,0]==1,2:] = 0
    return np.column_stack([*pieces,recent.reshape(len(x),40)])


def arrangement(start,n):
    return layout(start,n,'pool',RANDOM)


@torch.inference_mode()
def history(tools,start,workers):
    seats,table,roles = arrangement(start,WIDTH)
    env = native.Batch(start,WIDTH,workers,True,roles,BOT)
    buf,actors,_ = env.frame()
    step = np.zeros(WIDTH,int)
    ids,views = [],[]
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        tab,who,_ = np.array(actors).T
        rows = np.flatnonzero(who==seats[tab])
        t = tab[rows]
        step[t] += 1
        if len(t):
            ids.append(np.column_stack([start+t,who[rows],table[t],step[t]]))
            views.append(public(x[rows]))
        picks = tools[0][0](torch.from_numpy(x))[0].argmax(1)
        buf,actors,_ = env.step(picks.tolist())
    return dict(ids=np.concatenate(ids),views=np.concatenate(views))


def select(ids,start):
    rng = np.random.default_rng([RANDOM,start,4])
    first = np.flatnonzero(ids[:,9]<=3)
    hu,other = [rng.permutation(np.flatnonzero(ids[:,9]==g)) for g in [4,5]]
    target = max(WIDTH,len(first))
    need = target-len(first)
    n_hu = min(len(hu),max(need-len(other),min(64,need)))
    use = np.concatenate([first,hu[:n_hu],other[:need-n_hu]])
    require(len(use)==target and len(np.unique(use))==target,'探索节点不足')
    return rng.permutation(use)


@torch.inference_mode()
def sample(tools,start,workers):
    nets,prior,models = tools
    seats,table,roles = arrangement(start,WIDTH)
    env = native.Batch(start,WIDTH,workers,True,roles,BOT)
    buf,actors,_ = env.frame()
    step = np.zeros(WIDTH,int)
    first = np.zeros((WIDTH,2),int)
    rng = np.random.default_rng([RANDOM,start,2])
    early = rng.integers(1,5,WIDTH)
    late = rng.integers(5,15,WIDTH)
    records,obs,gaps,facts,values,refs,old = [],[],[],[],[],[],[]
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1)
        tab,who,_ = np.array(actors).T
        rows = np.flatnonzero(who==seats[tab])
        t0 = tab[rows]
        step[t0] += 1
        hu = actions(x[rows])[:,:,8].any(1)
        need = (first[t0]==0).any(1)|hu|(step[t0]==early[t0])|(step[t0]==late[t0])
        r,a,b,gap,k,proposal,f,small,v = decisions(env,nets,prior,actors,x,logits,rows[need])
        if len(r):
            forecast,take = estimates(models,x[r],a,b,gap,f,v)
            for i,row in enumerate(r):
                t,s,_ = actors[row]
                hit = (first[t]==0)&take[i,1:3]
                if hit.any():
                    source = int(hit[0])+2*int(hit[1])
                    first[t,hit] = step[t]
                elif k[i]==3:
                    source = 4
                elif step[t] in (early[t],late[t]):
                    source = 5
                else:
                    continue
                ref,rev = env.remember(t,s)
                records.append([start+t,s,rev,k[i],a[i],b[i],proposal[i],REPS,small[i],
                                source,table[t],step[t]])
                obs.append(x[row].copy())
                gaps.append(gap[i])
                facts.append(f[i])
                values.append(v[i])
                old.append(forecast[i,1:3,:2].copy())
                refs.append(ref)
        buf,actors,_ = env.step(picks.tolist())
    original = np.array([score(r,s)[:6] for r,s in zip(env.lai_results(),seats,strict=True)])
    raw = np.array(records,np.int64)
    use = select(raw,start)
    ids,xx,rr = raw[use],np.array(obs)[use],np.array(refs)[use]
    out = np.concatenate([replay(env,nets,rr[i:i+48],ids[i:i+48],xx[i:i+48],FUTURE)
                          for i in range(0,len(use),48)])
    return dict(ids=ids,obs=xx,gap=np.array(gaps)[use],facts=np.array(facts)[use],
                prior=np.array(values)[use],old=np.array(old)[use],out=out,
                screen=np.column_stack([seats,table,step,first,original]))

def check(d,start,n,hist):
    seats,tables,_ = arrangement(start,n)
    ids = d['ids']
    m = len(ids)
    ix = ids[:,0]-start
    require(((ix>=0)&(ix<n)).all() and (seats[ix]==ids[:,1]).all(),'墙号或座次错')
    if hist:
        v = d['views']
        r = v[:,306:].reshape(-1,10,4)
        require(ids.shape==(m,4) and v.shape==(m,346) and (ids[:,2]==tables[ix]).all()
                and (ids[:,3]>0).all() and not (r[:,:,1]==1).any()
                and not r[r[:,:,0]==1,2:].any(),'历史数据错误')
        return
    _,_,rev,k,a,b,proposal,reps,sm,group,table,step = ids.T
    x,gap,f,prev,old,y,screen = [d[j] for j in COLS[1:]]
    require(ids.shape==(m,12) and m>=n and x.shape==(m,INPUT) and gap.shape==prev.shape==(m,)
            and f.shape==(m,25) and old.shape==(m,2,2) and y.shape==(m,REPS,2,6)
            and screen.shape==(n,11) and (reps==REPS).all(),'形状不符')
    np.testing.assert_array_equal(screen[:,:2],np.column_stack([seats,tables]))
    require((table==tables[ix]).all() and (rev>=0).all() and len(np.unique(ids[:,[0,2]],axis=0))==m
            and ((step>0)&(step<=screen[ix,2])).all() and (group>=1).all() and (group<=5).all()
            and (k[group==4]==3).all() and (k[group==5]!=3).all()
            and (f[k!=3]==0).all() and (sm<=(k==3)).all() and ((proposal==3)==(k==3)).all(),
            '采样或来源不符')
    act = actions(x)
    j = np.arange(m)
    require((a!=b).all() and (a>=0).all() and (b>=0).all() and act[j,a,:10].any(1).all()
            and act[j,b,:10].any(1).all() and (categories(act)==k).all()
            and np.isfinite(prev).all() and np.isfinite(gap).all() and (gap>=0).all()
            and np.isfinite(old).all() and (old[:,:,1]>=0).all(),'候选或预测不符')
    for col in range(2):
        hit = (group<=3)&((group&(1<<col))!=0)
        first = screen[:,3+col]
        passed = old[:,col,0]>old[:,col,1]
        np.testing.assert_array_equal(np.sort(ix[hit]),np.flatnonzero(first))
        np.testing.assert_array_equal(hit,step==first[ix])
        require(passed[hit].all() and not (passed&((first[ix]==0)|(step<first[ix]))).any(),
                '旧策略首改不符')
    np.testing.assert_array_equal(y[:,0,0],screen[ix,5:])
    require(np.isin(y[...,1:],[0,1]).all() and (y[...,2:5]<=y[...,1:2]).all(),'结算异常')


def pieces(split):
    start,n = SPLITS[split]
    require(n%PART==0,'分片错误')
    return [(start+i,PART) for i in range(0,n,PART)]


def portion(root,key,start,n,sig):
    path = root/key/f'{start}.npz'
    meta = read(path.with_suffix('.json'))
    require(meta['design']==sig and meta['key']==key and meta['start']==start and meta['n']==n
            and sha(path)==meta['hash'],'分片不符')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in z.files}
    check(d,start,n,key.endswith('history'))
    return d,meta


def dataset(root,key):
    sig = setup(root)
    if key=='probe':
        require(read(root/'freeze.json')['design']==sig,'诊断只供冻结后读取')
    st = read(root/key/'done.json')
    require(st['design']==sig and st['n']==SPLITS[key][1],'未完成')
    blocks = []
    for start,n in pieces(key):
        d,m = portion(root,key,start,n,sig)
        require(m==st['parts'][str(start)],'索引变化')
        blocks.append(d)
    return {k:np.concatenate([v[k] for v in blocks]) for k in blocks[0]}


def init(root):
    global TOOLS
    torch.set_num_threads(1)
    TOOLS = engines(root)


def part(root,key,start,n,workers,sig):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return portion(root,key,start,n,sig)[1]
    t = time.monotonic()
    hist = key.endswith('history')
    function = history if hist else sample
    blocks = [function(TOOLS,start+i,workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([v[k] for v in blocks]) for k in blocks[0]}
    check(d,start,n,hist)
    save(path,**d)
    ids = d['ids']
    meta = dict(design=sig,key=key,hash=sha(path),start=start,n=n,workers=workers,
                rows=len(ids),pairs=0 if hist else len(ids)*REPS,
                counts=[] if hist else np.bincount(ids[:,9],minlength=6).tolist(),
                seconds=time.monotonic()-t)
    dump(path.with_suffix('.json'),meta)
    return meta


def execute(args,initializer,job,sig,mode,shards=pieces):
    root = args.root
    with ProcessPoolExecutor(args.jobs,initializer=initializer,initargs=(root,)) as pool:
        for key in args.splits:
            folder = root/key
            folder.mkdir(exist_ok=True,parents=True)
            t = time.monotonic()
            spans = shards(key)
            resumed = sum(n for s,n in spans if (folder/f'{s}.json').exists())
            futures = [pool.submit(job,root,key,s,n,args.workers,sig) for s,n in spans]
            records = {}
            for future in as_completed(futures):
                v = future.result()
                records[str(v['start'])] = v
                totals = {k:sum(m.get(k,0) for m in records.values()) for k in ('n','rows','pairs')}
                elapsed = time.monotonic()-t
                print(key,*totals.values(),round(elapsed,1),round((totals['n']-resumed)/elapsed,2),flush=True)
            path = folder/'done.json'
            require(totals['n']==sum(n for _,n in spans),'场次缺失')
            if not path.exists():
                dump(path,dict(design=sig,mode=mode,parts=records,jobs=args.jobs,resumed=resumed,
                               seconds=elapsed,**totals))
            else:
                require(read(path)['parts']==records,'分片变化')


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=['smoke','all','probe',*TRAIN])
    args = p.parse_args()
    if args.splits==['all']:
        args.splits = [*TRAIN,'probe']
    require('all' not in args.splits,'all 不能与单独分组混用')
    execute(args,init,part,setup(args.root,True),'collect')
