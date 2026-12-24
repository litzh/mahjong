"""M15 在新墙上截取 M14 三轮实战首改，按动作对分层补探索；旧首改只在诊断墙另存。"""
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import actions, categories, parser
from lai_collect import score
from ppo import sha
from reliable_collect import COLUMNS, PART, REPS, WIDTH, decisions, layout, replay
from reliable_fit import observations
from reliable_play import estimates
from small_data import read, require
from style_collect import BOARDS, SEEDS as PARENTS, engines, execute, public, setup as setup14
from style_fit import behavior, extend, load as load14
from value_walls import save

SEEDS = [151,152,153]
ARMS = ['latest','memory','explore']
SPLITS = dict(smoke=(240000001,512))
for i,s in enumerate(SEEDS):
    SPLITS[f'{s}/train'] = (241000001+i*2000000,20480)
    SPLITS[f'{s}/cal'] = (242000001+i*2000000,4096)
SPLITS.update(probe=(247000001,4096),test=(248000001,12288),
              weak=(249000001,4096),mixed=(250000001,4096))
BOT,FUTURE,RANDOM = 251000001,252000001,253000001
TRAIN = [k for k in SPLITS if '/' in k]
BUDGET,CAL = 12288,2048
SPEC = dict(arms=ARMS,seeds=SEEDS,parents=PARENTS,members=8,epochs=8,batch=256,
            lr=.002,decay=.02,ridge=80.,boot=48,penalty=1.)
ORDER = ['style141','style142','style143','m12','pure','pool']
DRAW = 20000
FIELDS = ['ids','obs','facts','gap','prior','out']
MIX = [4,2,1,1]


def setup(root,create=False):
    parent = root.parent/'m14-01'
    lock = read(parent/'freeze.json')
    require(lock['design']==setup14(parent),'M14 已变化')
    old = root.parent/'m13-01'
    old_lock = read(old/'freeze.json')
    history = [sha(old/'pool/train/done.json')]+[sha(parent/f'{s}/train/done.json') for s in PARENTS]
    require(history==[old_lock['pool']['sources_sha']['train']]+
            [lock[str(s)]['sources_sha']['train'] for s in PARENTS],'旧训练分片索引变化')
    spans = sorted(SPLITS.values())
    require(spans[0][0]>237100000 and all(a+n<=b for (a,n),(b,_) in zip(spans,spans[1:]))
            and sum(spans[-1])<BOT<FUTURE<RANDOM,'牌墙交叠')
    d = dict(schema='m15-v1',m14=sha(parent/'freeze.json'),m13=sha(old/'freeze.json'),
             history=history,splits={k:list(v) for k,v in SPLITS.items()},columns=COLUMNS,
             bits=ORDER,pool=MIX,boards=BOARDS,draws=DRAW,part=PART,width=WIDTH,reps=REPS,
             bot=BOT,future=FUTURE,sample=RANDOM,budget=BUDGET,cal=CAL,spec=SPEC,
             fractions=dict(latest=[8,0,0,0],memory=[6,1,1,0],explore=[4,1,1,2]),
             sources=['M14','M12','M13','random'],
             input='M12 forecast, visible observation, fixed public M14 reader, no M13/14 action predictions',
             exploration='random early/late nonfirst, round robin without replacement by action pair in table',
             calibration='same new M14-first calibration walls and same wall bootstrap per training seed',
             primary='memory minus latest, explore minus memory on L2; guard weak and mixed; compare no_draw',
             report='average four seats and three seeds inside each evaluation wall, paired wall bootstrap')
    path = root/'design.json'
    if create:
        root.mkdir(parents=True,exist_ok=True)
        if not path.exists():
            dump(path,d)
    require(read(path)==d,'实验设计变化')
    return sha(path)


def tools_for(root):
    setup(root)
    parent = root.parent/'m14-01'
    return *engines(parent),load14(parent)


def forecasts(old,models,x,a,b,gap,f,prior):
    orig,take = estimates(old,x,a,b,gap,f,prior)
    d = observations(x,a,b,gap,f,prior)
    signals = behavior(public(x))
    preds = []
    for reader,_,model in models:
        z = extend(d,orig[:,1:3,:2],reader.predict(signals))
        _,p,u = model.predict(z)
        preds.append(np.column_stack([p,u]))
    values = np.stack(preds,axis=1)
    return np.column_stack([values[:,:,0]>values[:,:,1],take[:,:3]]),values


def arrangement(start,n):
    return layout(start,n,'pool',RANDOM)


def codes(x,ids):
    act = actions(x)
    a,b = act[np.arange(len(ids))[:,None],ids[:,4:6],:10].argmax(2).T
    return 10*a+b


def stratified(ix,code,n,rng):
    """各动作对内打乱，按轮次抽取。没有查看分数或结算。"""
    if n==0:
        return ix[:0]
    groups = [rng.permutation(ix[code[ix]==v]) for v in np.unique(code[ix])]
    order = np.concatenate([np.arange(len(g)) for g in groups])
    return np.concatenate(groups)[np.lexsort((rng.random(len(order)),order))[:n]]


def select(ids,x,key,start):
    keep = np.flatnonzero(ids[:,9]!=0)
    if key.endswith('/cal'):
        return keep
    rng = np.random.default_rng([RANDOM,start,5])
    move = codes(x,ids)
    use = [keep]
    for i,m in enumerate(MIX):
        ix = np.flatnonzero((ids[:,9]==0)&(ids[:,10]==i))
        require(len(ix)>0,'探索池为空')
        n = min(len(ix),m*8)
        use.append(rng.permutation(ix)[:n] if key=='probe' else stratified(ix,move,n,rng))
    return rng.permutation(np.concatenate(use))


@torch.inference_mode()
def sample(tools,key,start,workers):
    nets,prior,old,models = tools
    seats,table,roles = arrangement(start,WIDTH)
    env = native.Batch(start,WIDTH,workers,True,roles,BOT)
    buf,actors,_ = env.frame()
    step = np.zeros(WIDTH,int)
    cols = 6 if key=='probe' else 3
    first = np.zeros((WIDTH,cols),int)
    rng = np.random.default_rng([RANDOM,start,2])
    early,late = rng.integers(1,5,WIDTH),rng.integers(5,15,WIDTH)
    records,obs,gaps,facts,values,refs,meta = [],[],[],[],[],[],[]
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1)
        tab,who,_ = np.array(actors).T
        rows = np.flatnonzero(who==seats[tab])
        t0 = tab[rows]
        step[t0] += 1
        explore = ((step[t0]==early[t0])|(step[t0]==late[t0])) & (not key.endswith('/cal'))
        need = (first[t0]==0).any(1)|explore
        r,a,b,gap,k,proposal,f,small,v = decisions(env,nets,prior,actors,x,logits,rows[need])
        if len(r):
            take,pred = forecasts(old,models,x[r],a,b,gap,f,v)
            for i,row in enumerate(r):
                t,s,_ = actors[row]
                hit = (first[t]==0)&take[i,:cols]
                if hit.any():
                    first[t,hit] = step[t]
                elif key.endswith('/cal') or step[t] not in (early[t],late[t]):
                    continue
                ref,rev = env.remember(t,s)
                mask = sum(1<<j for j in np.flatnonzero(hit))
                records.append([start+t,s,rev,k[i],a[i],b[i],proposal[i],REPS,small[i],
                                mask,table[t],step[t]])
                obs.append(x[row].copy())
                gaps.append(gap[i])
                facts.append(f[i])
                values.append(v[i])
                refs.append(ref)
                meta.append(pred[i])
        buf,actors,_ = env.step(picks.tolist())
    original = np.array([score(r,s)[:6] for r,s in zip(env.lai_results(),seats,strict=True)])
    raw,xx = np.array(records,np.int64),np.array(obs)
    use = select(raw,xx,key,start)
    ids,xx,rr = raw[use],xx[use],np.array(refs)[use]
    out = np.concatenate([replay(env,nets,rr[i:i+48],ids[i:i+48],xx[i:i+48],FUTURE)
                          for i in range(0,len(use),48)])
    return dict(ids=ids,obs=xx,gap=np.array(gaps)[use],facts=np.array(facts)[use],
                prior=np.array(values)[use],teachers=np.array(meta)[use],out=out,
                screen=np.column_stack([seats,table,step,first,original]))

def check(d,key,start,n):
    ids,x,f,gap,prior,y = [d[k] for k in FIELDS]
    screen,p = d['screen'],d['teachers']
    m = len(ids)
    cols = 6 if key=='probe' else 3
    require(ids.shape==(m,12) and x.shape==(m,INPUT) and gap.shape==prior.shape==(m,)
            and y.shape==(m,REPS,2,6) and f.shape==(m,25) and p.shape==(m,3,2)
            and screen.shape==(n,9+cols),'训练数据形状不符')
    wall,s,rev,k,a,b,src,reps,small,mask,table,step = ids.T
    ix = wall-start
    seats,tables,_ = arrangement(start,n)
    np.testing.assert_array_equal(screen[:,:2],np.column_stack([seats,tables]))
    require(((ix>=0)&(ix<n)).all() and (s==seats[ix]).all() and (table==tables[ix]).all()
            and (reps==REPS).all() and (rev>=0).all() and len(np.unique(ids[:,[0,2]],axis=0))==m
            and ((mask>=0)&(mask<2**cols)).all() and ((step>0)&(step<=screen[ix,2])).all(),
            '起点或重复数错误')
    require(np.isfinite(p).all() and (p[:,:,1]>=0).all() and np.isfinite(prior).all()
            and np.isfinite(gap).all() and (gap>=0).all() and (f[k!=3]==0).all()
            and ((k==3)==(src==3)).all() and (small<=(k==3)).all(),'候选信息异常')
    act = actions(x)
    j = np.arange(m)
    require((a!=b).all() and (a>=0).all() and (b>=0).all() and act[j,a,:10].any(1).all()
            and act[j,b,:10].any(1).all() and (categories(act)==k).all(),'候选不合法')
    for j in range(cols):
        hit = (mask&(1<<j))!=0
        first = screen[:,3+j]
        np.testing.assert_array_equal(np.sort(ix[hit]),np.flatnonzero(first))
        np.testing.assert_array_equal(hit,step==first[ix])
        if j<3:
            take = p[:,j,0]>p[:,j,1]
            require(take[hit].all() and not (take&((first[ix]==0)|(step<first[ix]))).any(),
                    'M14 首改不符')
    require(not key.endswith('/cal') or (mask>0).all(),'校准来源错误')
    np.testing.assert_array_equal(y[:,0,0],screen[ix,-6:])
    require(np.isin(y[...,1:],[0,1]).all() and (y[...,2:5]<=y[...,1:2]).all(),'结算异常')


def pieces(key):
    start,n = SPLITS[key]
    require(n%PART==0,'分片不齐')
    return [(start+i,PART) for i in range(0,n,PART)]


def portion(root,key,start,n,sig):
    path = root/key/f'{start}.npz'
    meta = read(path.with_suffix('.json'))
    require(meta['design']==sig and meta['key']==key and meta['start']==start and meta['n']==n
            and sha(path)==meta['hash'],'分片或来源变化')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in z.files}
    check(d,key,start,n)
    return d,meta


def dataset(root,key):
    sig = setup(root)
    if key=='probe':
        require(read(root/'freeze.json')['design']==sig,'诊断仅供冻结后读取')
    st = read(root/key/'done.json')
    require(st['design']==sig and st['mode']=='collect' and st['n']==SPLITS[key][1],'采集未完成')
    blocks = []
    for start,n in pieces(key):
        d,m = portion(root,key,start,n,sig)
        require(st['parts'][str(start)]==m,'索引变化')
        blocks.append(d)
    return {k:np.concatenate([d[k] for d in blocks]) for k in blocks[0]}


def init(root):
    global TOOLS
    torch.set_num_threads(1)
    TOOLS = tools_for(root)


def part(root,key,start,n,workers,sig):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return portion(root,key,start,n,sig)[1]
    t = time.monotonic()
    blocks = [sample(TOOLS,key,start+i,workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([v[k] for v in blocks]) for k in blocks[0]}
    check(d,key,start,n)
    save(path,**d)
    ids = d['ids']
    counts = [np.bincount(ids[m,10],minlength=4).tolist()
              for m in [(ids[:,9]&7)!=0,ids[:,9]==0]]
    st = dict(design=sig,key=key,start=start,n=n,hash=sha(path),workers=workers,
              rows=len(ids),pairs=len(ids)*REPS,counts=counts,seconds=time.monotonic()-t)
    dump(path.with_suffix('.json'),st)
    return st


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=['smoke','all','probe',*TRAIN])
    args = p.parse_args()
    if args.splits==['all']:
        args.splits = [*TRAIN,'probe']
    require('all' not in args.splits,'all 不能和其他分组合用')
    execute(args,init,part,setup(args.root,True),'collect',pieces)
