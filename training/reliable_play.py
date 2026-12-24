"""M13 同一批新墙对照 7 种正式策略，另保留校准前、未扣不确定性的诊断。"""
from concurrent.futures import ProcessPoolExecutor, as_completed
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import actions
from general_play import BOARDS, roles
from lai_collect import opportunities, score
from ppo import sha
from reliable_collect import (BOT,FUTURE,SPLITS,THRESHOLD,decisions,parser,pieces,
                              setup,tools_for)
from reliable_fit import SPEC,load_models,observations
from simple_walls import rule
from small_data import read, require
from small_fit import load_gate
from value_walls import save

CHOOSERS = ['m12','pure','pool','pure_raw','pool_raw','pure_cal','pool_cal']
POLICIES = ['a','m7','m11',*CHOOSERS,'l2']
WIDTH = 160
KEYS = ['walls','results','changes','pred','prior_flags']


def plan(root):
    sig = setup(root)
    old = read(root.parent/'m11-01/rule.json')
    require(old['parent']==sha(root.parent/'m123-01/student/model.pt') and
            old['m7']==sha(root.parent/'m7-01/gate.pt'),'M11 对照变化')
    return dict(schema='m13-arena-v1',design=sig,freeze=sha(root/'freeze.json'),
                eleven=sha(root.parent/'m11-01/rule.json'),policies=POLICIES,choosers=CHOOSERS,
                width=WIDTH,boards=BOARDS,controls='raw > 0; calibrated > 0; calibrated > spread')


def load_tools(root):
    nets,prior = tools_for(root)
    new = load_models(root)
    seven = load_gate(root.parent/'m7-01',root.parent/'m123-01/student/model.pt')
    return nets,prior,new,seven


def estimates(models,x,a,b,gap,facts,old):
    d = observations(x,a,b,gap,facts,old)
    prev = np.column_stack([old,np.zeros(len(old)),old,old])
    active,raw,cal = [],[],[]
    for model in models:
        y,p,u = model.predict(d)
        active.append(np.column_stack([p,u,y,old]))
        raw.append(np.column_stack([y,np.zeros(len(y)),y,old]))
        cal.append(np.column_stack([p,np.zeros(len(y)),y,old]))
    pred = np.stack([prev,*active,*raw,*cal],axis=1)
    take = pred[:,:,0]>SPEC['penalty']*pred[:,:,1]
    take[:,0] = old>THRESHOLD
    return pred,take


@torch.inference_mode()
def play(tools,start,n,seat,opp,workers,*,choosers=CHOOSERS,predict=estimates,
         bot=BOT,future=FUTURE):
    nets,prior,new,seven = tools
    env = native.Batch(start,n,workers,True,roles(n,seat,opp),bot)
    buf,actors,_ = env.frame()
    ix = np.arange(n)
    branch = np.tile(ix[:,None],(1,len(choosers)))
    m7,m11 = ix.copy(),ix.copy()
    pending_seven = set()
    tried = np.zeros(n,bool)
    # 各策略的首次改动类别、动作种类和合格小和分组。
    changes = np.full((n,len(choosers),4),-1,int)
    pred = np.zeros(changes.shape)
    total = n
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        base = logits.argmax(1)
        picks = base.tolist()
        act = actions(x)
        table = np.array([t for t,_,_ in actors])
        orig = np.flatnonzero(table<n)
        more = []
        alt_table = {}

        def fork(r,b):
            nonlocal total
            t = int(table[r])
            if (t,b) not in alt_table:
                j,_ = env.repeat_pair(t,int(base[r]),int(b),future,1)
                require(j==total,'评测分支错位')
                total += 1
                more.append(int(b))
                alt_table[t,b] = j
            return alt_table[t,b]

        # M11 的杠补可能与其他备选相同。它随后仍有一次过和资格，单独开桌。
        for r,k,g in opportunities(x,base,logits):
            t = table[r]
            if t>=n or tried[t]:
                continue
            tried[t] = True
            initial = native.opening_lai(int(start+t),seat)
            pick = k if rule(x[r],k,g,[logits[r,k]-logits[r,g]],initial) else g
            if pick!=base[r]:
                j,_ = env.repeat_pair(int(t),int(base[r]),int(pick),future,1)
                require(j==total,'M11 分支错位')
                total += 1
                more.append(int(pick))
                m11[t] = j
                pending_seven.add(j)

        for r in np.flatnonzero(act[np.arange(len(x)),base,8]):
            t = int(table[r])
            if t>=n and t not in pending_seven:
                continue
            opt = env.small_option(t)
            if opt and seven(opt[2]):
                if t<n:
                    m7[t] = fork(r,opt[1])
                else:
                    picks[r] = opt[1]
                    pending_seven.remove(t)

        u = table[orig]
        rows = orig[(branch[u]==u[:,None]).any(1)]
        r,a,b,gap,k,_,f,small,old = decisions(env,nets,prior,actors,x,logits,rows)
        if len(r):
            forecast,take = predict(new,x[r],a,b,gap,f,old)
            t = table[r]
            take &= branch[t]==t[:,None]
            for i in np.flatnonzero(take.any(1)):
                dest = fork(r[i],b[i])
                select = take[i]
                branch[t[i],select] = dest
                pred[t[i],select] = forecast[i,select]
                changes[t[i],select] = [k[i],act[r[i],a[i],:10].argmax(),
                                        act[r[i],b[i],:10].argmax(),small[i]]
        buf,actors,_ = env.step(picks+more)

    end = np.array([score(r,seat)[:6] for r in env.lai_results()])
    require(len(end)==total,'缺失终局')
    flags = np.column_stack([m7!=ix,m11!=ix])
    m11 = np.where(m11==ix,m7,m11)
    return dict(results=end[np.column_stack([ix,m7,m11,branch])],
                changes=changes,pred=pred,prior_flags=flags)


def reference(start,n,opponents,workers,bot=BOT):
    if opponents==[2,2,2]:
        env = native.Batch(start,n,workers,False,[[2]*4]*n,bot)
        return np.array([[score(r,s)[:6] for s in range(4)] for r in env.lai_results()])
    refs = []
    for s in range(4):
        env = native.Batch(start,n,workers,False,roles(n,s,opponents,True),bot)
        refs.append([score(r,s)[:6] for r in env.lai_results()])
    return np.stack(refs,axis=1)


def block(tools,start,n,opp,workers):
    seats = [play(tools,start,n,s,opp,workers) for s in range(4)]
    d = {k:np.stack([v[k] for v in seats],axis=1) for k in seats[0]}
    d['walls'] = np.arange(start,start+n)
    ref = reference(start,n,opp,workers)
    d['results'] = np.concatenate([d['results'],ref[:,:,None,:]],axis=2)
    return d


def validate(d,start,n,key):
    w,y,c,p,flags = (d[k] for k in KEYS)
    np.testing.assert_array_equal(w,np.arange(start,start+n))
    require(y.shape==(n,4,len(POLICIES),6) and c.shape==p.shape==(n,4,len(CHOOSERS),4)
            and flags.shape==(n,4,2),'对战维度错误')
    require(np.isfinite(p).all() and np.isin(y[...,1:],[0,1]).all() and
            (y[...,2:5]<=y[...,1:2]).all(),'结算异常')
    if key=='test':
        require((y[:,:,-1,0].sum(1)==0).all() and (y[:,:,-1,1].sum(1)<=1).all(),
                '四家 L2 不守恒')
    np.testing.assert_array_equal(y[:,:,1][~flags[:,:,0]],y[:,:,0][~flags[:,:,0]])
    np.testing.assert_array_equal(y[:,:,2][~flags[:,:,1]],y[:,:,1][~flags[:,:,1]])
    require(np.isin(c[...,0],[-1,0,1,2,3]).all() and (p[...,1]>=0).all(),'改打记录异常')
    mask = c[...,0]>=0
    require((p[...,0][mask]>SPEC['penalty']*p[...,1][mask]).all() and
            ((p[:,:,0,0]>THRESHOLD)==mask[:,:,0]).all() and (p[~mask]==0).all(),
            '门槛不一致')
    expected = np.broadcast_to(y[:,:,:1],y[:,:,3:-1].shape)
    np.testing.assert_array_equal(y[:,:,3:-1][~mask],expected[~mask])


def load_piece(root,key,start,n,recipe):
    path = root/key/f'{start}.npz'
    meta = read(path.with_suffix('.json'))
    require(meta['eval']==recipe and meta['hash']==sha(path) and meta['start']==start
            and meta['n']==n and meta['key']==key,'评测分片校验错误')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in KEYS}
    validate(d,start,n,key)
    return d,meta


def load_results(root,key):
    require(read(root/'evaluation.json')==plan(root),'评测计划不一致')
    signature = sha(root/'evaluation.json')
    st = read(root/key/'done.json')
    require(st['eval']==signature and st['n']==SPLITS[key][1],'场次不完整')
    blocks = []
    for start,n in pieces(key):
        d,meta = load_piece(root,key,start,n,signature)
        require(meta==st['parts'][str(start)],'分片变化')
        blocks.append(d)
    return {k:np.concatenate([b[k] for b in blocks]) for k in KEYS}


def init(root):
    global TOOLS
    TOOLS = load_tools(root)


def part(root,key,start,n,workers,signature):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return load_piece(root,key,start,n,signature)[1]
    t = time.monotonic()
    data = [block(TOOLS,start+i,min(WIDTH,n-i),BOARDS[key],workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([b[k] for b in data]) for k in KEYS}
    validate(d,start,n,key)
    save(path,**d)
    meta = dict(eval=signature,hash=sha(path),key=key,start=start,n=n,
                seconds=time.monotonic()-t,workers=workers)
    dump(path.with_suffix('.json'),meta)
    return meta


def run(args):
    root = args.root
    path = root/'evaluation.json'
    recipe = plan(root)
    if not path.exists():
        dump(path,recipe)
    require(read(path)==recipe, '评测计划变化')
    signature = sha(path)
    with ProcessPoolExecutor(args.jobs,initializer=init,initargs=(root,)) as pool:
        for key in args.splits:
            folder = root/key
            folder.mkdir(exist_ok=True)
            t = time.monotonic()
            resumed = sum(n for start,n in pieces(key) if (folder/f'{start}.json').exists())
            futures = [pool.submit(part,root,key,start,n,args.workers,signature)
                       for start,n in pieces(key)]
            records = {}
            count = 0
            for job in as_completed(futures):
                meta = job.result()
                records[str(meta['start'])] = meta
                count += meta['n']
                elapsed = time.monotonic()-t
                print(key,count,round(elapsed,1),round((count-resumed)/elapsed,2),flush=True)
            require(count==SPLITS[key][1], '未跑满')
            path = folder/'done.json'
            if not path.exists():
                dump(path,dict(eval=signature,n=count,seconds=elapsed,resumed=resumed,
                               parts=records,jobs=args.jobs))
            else:
                require(read(path)['parts']==records, '评测记录变化')


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=BOARDS)
    run(p.parse_args())
