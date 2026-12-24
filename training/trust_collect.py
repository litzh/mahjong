"""M16 在新墙截取旧策略和当前策略的首改，先抽样再比较原动作与备选。"""
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import actions, categories, parser
from lai_collect import score
from ppo import sha
from reliable_collect import COLUMNS, PART, REPS, decisions, layout, replay
from reliable_fit import observations
from reliable_play import estimates
from replay_collect import (BOARDS, DRAW, MIX, SEEDS as PARENTS, codes, public, setup as setup15,
                            stratified)
from replay_fit import features
from replay_play import TEACHERS, tools_for as tools15
from small_data import read, require
from style_collect import execute
from style_fit import behavior, extend
from value_walls import save

SEEDS = [161,162,163]
ARMS = ['prior','current','wide']
MAIN = ['explore'+str(s) for s in PARENTS]
STRESS = 'latest152'
ORIGINS = [*MAIN,STRESS]
STUDIES = [*map(str,SEEDS),'stress']
NEW = [arm+s for s in STUDIES for arm in ARMS]
PROBE = [*ORIGINS,*NEW]
CAL = [str(s) for s in SEEDS]
SPLITS = dict(smoke=(260000001,512))
for j,key in enumerate(CAL):
    SPLITS[key] = (261000001+j*1000000,12288)
SPLITS.update(probe=(264000001,4096),test=(265000001,12288),weak=(266000001,4096),
              mixed=(267000001,4096))
BOT,FUTURE,RANDOM = 268000001,269000001,270000001
WIDTH = 256
BUDGET = 2048
SPEC = dict(arms=ARMS,seeds=SEEDS,parents=ORIGINS,boot=48,ridge=80.,penalty=1.,
            high=30.,shortfall=100.,group_gap=30.,min_walls=100,weak_margin=2.,
            budget=BUDGET,exploration=.25)
FIELDS = ['ids','obs','gap','facts','prior','out','pred','screen','candidates','index','prev']


def labels(key):
    if key=='probe':
        return PROBE
    idx = 1 if key=='smoke' else CAL.index(key)
    return [*TEACHERS,MAIN[idx]]+([STRESS] if idx==1 else [])


def setup(root,create=False):
    prev = root.parent/'m15-01'
    require(read(prev/'freeze.json')['design']==setup15(prev),'旧模型设计不符')
    spans = sorted(SPLITS.values())
    require(spans[0][0]>254100000 and all(s+n<=r for (s,n),(r,_) in zip(spans,spans[1:]))
            and sum(spans[-1])<BOT<FUTURE<RANDOM,'实战与校准牌墙交叠')
    d = dict(schema='m16-v1',m15=sha(prev/'freeze.json'),m15_eval=sha(prev/'evaluation.json'),
             splits={k:list(v) for k,v in SPLITS.items()},columns=COLUMNS,
             bits={k:labels(k) for k in ['smoke',*CAL,'probe']},tables=MIX,boards=BOARDS,
             draws=DRAW,part=PART,width=WIDTH,reps=REPS,bot=BOT,future=FUTURE,sample=RANDOM,spec=SPEC,
             sampler='M14 union, 64 per 256; all own firsts; up to 32 stratified early/late nonfirsts',
             budget='uniform up to 2048 per arm; if short shrink all to largest feasible multiple of 64',
             calibration='frozen M15 raw networks; ridge residuals, same wall weights, first p > u once',
             probe='independent all firsts by each of four original and twelve recalibrated policies',
             primary='L2 selected mean overprediction, net and P(loss and pred-actual>=100) per seat; current-prior and wide-current',
             weak='compare each to paired M15 explore; preserve if one-sided 95% lower bound > -2 points',
             severe='direction mean pred-actual >=30 with >=100 walls per seed; also track 0->2,2->0,2->1,small and p>=30 separately',
             stress='latest152 paired separately, excluded from primary averages',
             inference='average seeds and seats inside wall; paired wall bootstrap; no tuning on probe or arena')
    path = root/'design.json'
    if create:
        root.mkdir(parents=True,exist_ok=True)
        if not path.exists():
            dump(path,d)
    require(read(path)==d,'实验设计变化')
    return sha(path)


def signature(root,key):
    sig = setup(root)
    if key=='probe':
        require(read(root/'freeze.json')['design']==sig,'诊断前须冻结模型')
        return sha(root/'freeze.json')
    return sig


def arrangement(start,n):
    return layout(start,n,'pool',RANDOM)


def forecasts(models,key,x,a,b,gap,f,prior):
    if key=='probe':
        from trust_play import predict_probe
        return predict_probe(models,x,a,b,gap,f,prior)
    old,(parent,learned) = models
    orig,_ = estimates(old,x,a,b,gap,f,prior)
    data = observations(x,a,b,gap,f,prior)
    signals = behavior(public(x))
    prob = [r.predict(signals) for r,_ in learned]
    preds = []
    for j,(_,_,model) in enumerate(parent):
        _,p,u = model.predict(extend(data,orig[:,1:3,:2],prob[j]))
        preds.append(np.column_stack([p,u]))
    j = 1 if key=='smoke' else CAL.index(key)
    z = features(data,prob[j])
    for idx in ([2,0] if j==1 else [2]):
        _,p,u = learned[j][1][idx].predict(z)
        preds.append(np.column_stack([p,u]))
    return np.stack(preds,axis=1)


def select(ids,move,key,start):
    # 对旧代并集先均匀薄采样，避免按命中策略数加权。与当前首改重合也只重放一次。
    if key=='probe':
        return np.arange(len(ids)),np.zeros(len(ids),bool)
    rng = np.random.default_rng([RANDOM,start,5])
    mask = ids[:,9]
    prev = np.zeros(len(ids),bool)
    keep = (mask&24)>0
    for i,units in enumerate(MIX):
        table = ids[:,10]==i
        ix = np.flatnonzero(table&((mask&7)>0))
        prev[rng.permutation(ix)[:units*8]] = True
        ix = np.flatnonzero(table&(mask==0))
        use = stratified(ix,move,min(len(ix),units*4),rng)
        keep[use] = True
    chosen = np.flatnonzero(prev|keep)
    return chosen,prev[chosen]


@torch.inference_mode()
def sample(tools,key,start,workers):
    nets,prior,models,_ = tools
    probe = key=='probe'
    n = WIDTH//2 if probe else WIDTH
    seats,table,roles = arrangement(start,n)
    env = native.Batch(start,n,workers,True,roles,BOT)
    buf,actors,_ = env.frame()
    step = np.zeros(n,int)
    first = np.zeros((n,len(labels(key))),int)
    rng = np.random.default_rng([RANDOM,start,2])
    early,late = rng.integers(1,5,n),rng.integers(5,15,n)
    records,obs,gaps,facts,values,refs,meta = [],[],[],[],[],[],[]
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1)
        tab,who,_ = np.array(actors).T
        rows = np.flatnonzero(who==seats[tab])
        t0 = tab[rows]
        step[t0] += 1
        explore = ((step[t0]==early[t0])|(step[t0]==late[t0])) & (not probe)
        need = (first[t0]==0).any(1)|explore
        r,a,b,gap,k,proposal,f,small,v = decisions(env,nets,prior,actors,x,logits,rows[need])
        if len(r):
            pred = forecasts(models,key,x[r],a,b,gap,f,v)
            take = pred[:,:,0]>SPEC['penalty']*pred[:,:,1]
            for i,row in enumerate(r):
                t,s,_ = actors[row]
                hit = (first[t]==0)&take[i]
                if hit.any():
                    first[t,hit] = step[t]
                elif probe or step[t] not in (early[t],late[t]):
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
    move = codes(xx,raw)
    use,prev = select(raw,move,key,start)
    ids,xx,rr = raw[use],xx[use],np.array(refs)[use]
    out = np.concatenate([replay(env,nets,rr[i:i+48],ids[i:i+48],xx[i:i+48],FUTURE)
                          for i in range(0,len(use),48)])
    return dict(ids=ids,obs=xx,gap=np.array(gaps)[use],facts=np.array(facts)[use],
                prior=np.array(values)[use],pred=np.array(meta)[use],out=out,
                screen=np.column_stack([seats,table,step,first,original]),
                candidates=np.column_stack([raw,move]),index=use,prev=prev)


def merge(blocks):
    counts = [len(d['candidates']) for d in blocks]
    d = {k:np.concatenate([v[k] for v in blocks]) for k in FIELDS}
    d['index'] = np.concatenate([v['index']+n for v,n in zip(blocks,np.cumsum([0]+counts[:-1]),strict=True)])
    return d

def check(d,key,start,n):
    ids,x,f,gap,prior,y = [d[k] for k in ('ids','obs','facts','gap','prior','out')]
    screen,p,raw = d['screen'],d['pred'],d['candidates']
    m,cols = len(ids),len(labels(key))
    require(ids.shape==(m,12) and x.shape==(m,INPUT) and gap.shape==prior.shape==(m,)
            and y.shape==(m,REPS,2,6) and f.shape==(m,25) and p.shape==(m,cols,2)
            and screen.shape==(n,9+cols) and raw.shape[1]==13,'数据形状不符')
    wall,s,rev,k,a,b,src,reps,small,mask,table,step,move = raw.T
    ix = wall-start
    seats,tables,_ = arrangement(start,n)
    np.testing.assert_array_equal(screen[:,:2],np.column_stack([seats,tables]))
    require(((ix>=0)&(ix<n)).all() and (s==seats[ix]).all() and (table==tables[ix]).all()
            and (reps==REPS).all() and (rev>=0).all() and len(np.unique(raw[:,[0,2]],axis=0))==len(raw)
            and ((mask>=0)&(mask<2**cols)).all() and ((step>0)&(step<=screen[ix,2])).all()
            and (a!=b).all() and (a>=0).all() and (b>=0).all() and ((k==3)==(src==3)).all()
            and (small<=(k==3)).all(),'候选记录错误')
    for j in range(cols):
        hit = (mask&(1<<j))!=0
        first = screen[:,3+j]
        np.testing.assert_array_equal(np.sort(ix[hit]),np.flatnonzero(first))
        np.testing.assert_array_equal(hit,step==first[ix])
    chosen,prior_rows = [],[]
    width = WIDTH//2 if key=='probe' else WIDTH
    for off in range(0,n,width):
        block = np.flatnonzero((ix>=off)&(ix<off+width))
        use,prev = select(raw[block,:12],move[block],key,start+off)
        chosen.append(block[use])
        prior_rows.append(prev)
    np.testing.assert_array_equal(d['index'],np.concatenate(chosen))
    np.testing.assert_array_equal(d['prev'],np.concatenate(prior_rows))
    np.testing.assert_array_equal(ids,raw[d['index'],:12])
    np.testing.assert_array_equal(codes(x,ids),move[d['index']])
    act,j = actions(x),np.arange(m)
    require(np.isfinite(p).all() and (p[:,:,1]>=0).all() and np.isfinite(prior).all()
            and np.isfinite(gap).all() and (gap>=0).all() and (f[ids[:,3]!=3]==0).all()
            and act[j,ids[:,4],:10].any(1).all() and act[j,ids[:,5],:10].any(1).all()
            and (categories(act)==ids[:,3]).all(),'观测异常')
    when = screen[ids[:,0]-start,3:3+cols]
    take = p[:,:,0]>SPEC['penalty']*p[:,:,1]
    require((take[when==ids[:,11,None]]).all() and
            not (take&((when==0)|(ids[:,11,None]<when))).any(),'首改时刻与估值不符')
    np.testing.assert_array_equal(y[:,0,0],screen[ids[:,0]-start,-6:])
    require(np.isin(y[...,1:],[0,1]).all() and (y[...,2:5]<=y[...,1:2]).all(),'结算异常')


def pieces(key):
    start,n = SPLITS[key]
    require(n%PART==0,'分片不齐')
    return [(start+i,PART) for i in range(0,n,PART)]


def portion(root,key,start,n,sig):
    path = root/key/f'{start}.npz'
    meta = read(path.with_suffix('.json'))
    require(meta['design']==sig and meta['key']==key and meta['start']==start and meta['n']==n
            and sha(path)==meta['hash'],'分片变化')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in z.files}
    check(d,key,start,n)
    return d,meta


def dataset(root,key):
    sig = signature(root,key)
    st = read(root/key/'done.json')
    require(st['design']==sig and st['mode']=='collect' and st['n']==SPLITS[key][1],'采集未完成')
    blocks = []
    for start,n in pieces(key):
        d,m = portion(root,key,start,n,sig)
        require(st['parts'][str(start)]==m,'索引变化')
        blocks.append(d)
    return merge(blocks)


def init(root):
    global TOOLS
    torch.set_num_threads(1)
    TOOLS = tools15(root.parent/'m15-01')


def init_probe(root):
    global TOOLS
    from trust_play import tools_for
    torch.set_num_threads(1)
    TOOLS = tools_for(root)


def part(root,key,start,n,workers,sig):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return portion(root,key,start,n,sig)[1]
    t = time.monotonic()
    width = WIDTH//2 if key=='probe' else WIDTH
    d = merge([sample(TOOLS,key,start+i,workers) for i in range(0,n,width)])
    check(d,key,start,n)
    save(path,**d)
    ids = d['ids']
    groups = [d['prev'],(ids[:,9]&8)>0,(ids[:,9]&16)>0,ids[:,9]==0]
    st = dict(design=sig,key=key,start=start,n=n,hash=sha(path),workers=workers,
              rows=len(ids),pairs=len(ids)*REPS,seconds=time.monotonic()-t,
              counts=[np.bincount(ids[m,10],minlength=4).tolist() for m in groups])
    dump(path.with_suffix('.json'),st)
    return st


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=['smoke','cal','probe',*CAL])
    args = p.parse_args()
    setup(args.root,True)
    if args.splits==['cal']:
        args.splits = CAL
    require('cal' not in args.splits and ('probe' not in args.splits or args.splits==['probe']),
            '校准与冻结后诊断不能混合采集')
    execute(args,init_probe if args.splits==['probe'] else init,part,
            signature(args.root,args.splits[0]),'collect',pieces)
