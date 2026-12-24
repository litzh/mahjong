"""冻结后正式同墙评测。共享首段，选择分歧时复制原桌，沿各自实际路径走到终局。"""
from concurrent.futures import ProcessPoolExecutor, as_completed
import time

import numpy as np
import torch

from bridge import dump, native, INPUT
from general_collect import (BOT, FUTURE, SPLITS, SOURCES, actions, categories, models,
                             parser, proposals, setup)
from general_fit import load_pair
from lai_collect import opportunities, score
from ppo import sha
from simple_walls import rule
from small_data import read, require
from small_fit import load_gate
from value_walls import save

POLICIES = ['a','m7','m11','m12','hu','blind_hu','nonhu','l2']
BOARDS = dict(test=[2,2,2],weak=[1,1,1],mixed=[1,2,3])
DATA = ['walls','results','hu','change','prediction','continue_out','eleven']
WIDTH, PART = 160, 512


def plan(root):
    lock = read(root/'freeze.json')
    old = read(root.parent/'m11-01/rule.json')
    require(old['parent']==sha(root.parent/SOURCES[0]) and
            old['m7']==sha(root.parent/'m7-01/gate.pt') and setup(root)==lock['design']
            and sha(root/'model.pt')==lock['model'], '对比模型摘要不符')
    return dict(design=lock['design'],freeze=sha(root/'freeze.json'),
                prior=sha(root.parent/'m11-01/rule.json'), policies=POLICIES,
                opponents=BOARDS, width=WIDTH, part=PART, schema='m12-eval-1')


def tools_for(root):
    nets = models(root)
    full,blind = load_pair(root)
    seven = load_gate(root.parent/'m7-01',root.parent/SOURCES[0])
    return nets,full,blind,seven


def roles(n, seat, opponents, baseline=False):
    # 依本座顺时针摆放另三家，桌型与目标座不混淆。
    row = np.roll([2 if baseline else 0,*opponents],seat).tolist()
    return [row]*n


def decision(nets,full,x,logits,base):
    b,_ = proposals(nets,x,logits,base)
    gap = logits[np.arange(len(x)),base]-logits[np.arange(len(x)),b]
    values = full.choices(x,base,b,gap,np.zeros((len(x),25)))
    return b,values,values>full.p['margin']


def hu_predictions(x,logits,base,alt,facts,estimators):
    gap = logits[np.arange(len(x)),base]-logits[np.arange(len(x)),alt]
    return [v.choices(x,base,alt,gap,facts) for v in estimators]


@torch.inference_mode()
def play(tools,start,n,seat,opponents,workers):
    nets,full,blind,seven = tools
    env = native.Batch(start,n,workers,True,roles(n,seat,opponents),BOT)
    # 各策略用同一张原桌直到第一次与 A 不同。M11 杠补分支仍有一次过和机会。
    buf,actors,_ = env.frame()
    idx = np.arange(n)
    m11 = idx.copy()
    m12 = idx.copy()
    alt_hu = idx.copy()
    eligible = np.ones(n,bool)
    after_gang = set()
    total = n
    # 可和、合格小和、自摸、M7过、M12只管和牌时过、去掉和牌特征时过
    h = np.zeros((n,6),int)
    # M12 首次改动类别、原动作种类、替代种类、预测分差另存
    change = np.full((n,3),-1,int)
    pred = np.zeros((n,3),float)
    # M11 是否改变留杠、是否过和
    eleven = np.zeros((n,2),int)
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        base = logits.argmax(1)
        act = actions(x)
        typ = categories(act)
        table = np.array([t for t,_,_ in actors])
        picks = base.tolist()
        more = []

        def fork(row,b):
            nonlocal total
            first,_ = env.repeat_pair(int(table[row]),int(base[row]),int(b),FUTURE,1)
            require(first==total, '评测分支索引错位')
            more.append(int(b))
            total += 1
            return first

        orig = np.flatnonzero(table<n)
        u = table[orig]
        rows = orig[(m12[u]==u)&(typ[orig]!=3)]
        if len(rows):
            alt,values,take = decision(nets,full,x[rows],logits[rows],base[rows])
            for i in np.flatnonzero(take):
                r,b = rows[i],alt[i]
                t = table[r]
                m12[t] = fork(r,b)
                change[t] = [typ[r],act[r,base[r],:10].argmax(),act[r,b,:10].argmax()]
                pred[t,0] = values[i]

        # M11 与 M12 分开决策，留杠资格只在原桌首次有效时消耗。
        for r,k,g in opportunities(x,base,logits):
            t = table[r]
            if t>=n or not eligible[t]:
                continue
            eligible[t] = False
            opening = native.opening_lai(int(start+t),seat)
            pick = k if rule(x[r],k,g,[logits[r,k]-logits[r,g]],opening) else g
            if pick!=base[r]:
                m11[t] = fork(r,pick)
                after_gang.add(int(m11[t]))
                eleven[t,0] = 1

        hu_rows, alternatives, facts = [], [], []
        for r in np.flatnonzero(typ==3):
            t = int(table[r])
            require(act[r,base[r],8]>0, 'A 未按预期报和')
            if t in after_gang:
                opt = env.small_option(t)
                if opt and seven(opt[2]):
                    picks[r] = opt[1]
                    eleven[m11==t,1] = 1
                    after_gang.remove(t)
                continue
            if t>=n:
                continue
            opt = env.general_hu(t)
            if not opt:
                continue
            b,f,small = opt
            hu_rows.append(r)
            alternatives.append(b)
            facts.append(f)
            h[t,:3] = [1,int(small),f[2]]
            # 独立核对 M7 原始决策入口，模型训练和推理均不读其返回值。
            ref = env.small_option(t)
            require(small==(ref is not None) and
                    (ref is None or (ref[1]==b and ref[2]==f)), 'M7 可见候选变化')
            h[t,3] = int(ref is not None and seven(ref[2]))
            if m11[t]==t:
                eleven[t,1] = h[t,3]
        if hu_rows:
            alt = np.array(alternatives)
            scores,masked = hu_predictions(x[hu_rows],logits[hu_rows],base[hu_rows],
                                           alt,np.array(facts),[full,blind])
            for i,r in enumerate(hu_rows):
                t = table[r]
                h[t,4:] = [scores[i]>full.p['margin'], masked[i]>blind.p['margin']]
                pred[t,1:] = [scores[i],masked[i]]
                # 记录所有继续打的反事实，包括没有被选择的机会，不反馈给选牌流程。
                alt_hu[t] = fork(r,alt[i])
                if m12[t]==t and h[t,4]:
                    m12[t] = alt_hu[t]
                    change[t] = [3,8,act[r,alt[i],:10].argmax()]
                    pred[t,0] = scores[i]
        buf,actors,_ = env.step(picks+more)

    end = np.array([score(r,seat)[:6] for r in env.lai_results()])
    require(len(end)==total,'终局丢失')
    m7 = np.where(h[:,3],alt_hu,idx)
    m11 = np.where(m11==idx,m7,m11)
    only = np.where(h[:,4],alt_hu,idx)
    ablate = np.where(h[:,5],alt_hu,idx)
    nonhu = np.where(change[:,0]==3,idx,m12)
    return dict(results=end[np.column_stack([idx,m7,m11,m12,only,ablate,nonhu])],
                hu=h,change=change,prediction=pred,continue_out=end[alt_hu],eleven=eleven)


def reference(start,n,opponents,workers):
    # 全 L2 对照只需一桌，异质桌则逐座替换。
    if opponents==[2,2,2]:
        env = native.Batch(start,n,workers,False,[[2]*4]*n,BOT)
        return np.array([[score(r,s)[:6] for s in range(4)] for r in env.lai_results()])
    rows = []
    for seat in range(4):
        env = native.Batch(start,n,workers,False,roles(n,seat,opponents,True),BOT)
        rows.append([score(r,seat)[:6] for r in env.lai_results()])
    return np.stack(rows,axis=1)


def block(tools,start,n,opponents,workers):
    seats = [play(tools,start,n,s,opponents,workers) for s in range(4)]
    d = {k:np.stack([v[k] for v in seats],axis=1) for k in seats[0]}
    ref = reference(start,n,opponents,workers)
    d['walls'] = np.arange(start,start+n)
    d['results'] = np.concatenate([d['results'],ref[:,:,None,:]],axis=2)
    return d

def validate(d,start,n,key,margin,blind_margin):
    wall,y,h,change,pred,continued,eleven = (d[k] for k in DATA)
    np.testing.assert_array_equal(wall,np.arange(start,start+n))
    require(y.shape==(n,4,len(POLICIES),6) and h.shape==(n,4,6) and change.shape==pred.shape==(n,4,3)
            and continued.shape==(n,4,6) and eleven.shape==(n,4,2), '评测分片形状错误')
    a,m7,m11,m12,only,blind,other,l2 = np.moveaxis(y,2,0)
    require(np.isfinite(pred).all() and np.isin(h,[0,1]).all() and np.isin(eleven,[0,1]).all()
            and (h[...,1:]<=h[...,:1]).all() and (h[...,3]<=h[...,1]).all()
            and np.isin(y[...,1:],[0,1]).all() and (y[...,2:5]<=y[...,1:2]).all(), '和牌记录异常')
    if key=='test':
        require((l2[...,0].sum(1)==0).all() and (l2[...,1].sum(1)<=1).all(),'L2 对照不守恒')
    for j,v in enumerate([m7,only,blind]):
        np.testing.assert_array_equal(v,np.where(h[...,3+j,None],continued,a))
    np.testing.assert_array_equal(h[...,4],(h[...,0]>0)&(pred[...,1]>margin))
    np.testing.assert_array_equal(h[...,5],(h[...,0]>0)&(pred[...,2]>blind_margin))
    kind = change[...,0]
    other_move = (kind>=0)&(kind!=3)
    require(np.isin(kind,[-1,0,1,2,3]).all() and
            (pred[...,0][kind>=0]>margin).all(),'实际改打与门槛不符')
    np.testing.assert_array_equal(m12[~other_move],only[~other_move])
    np.testing.assert_array_equal(other[~other_move],a[~other_move])
    np.testing.assert_array_equal(other[other_move],m12[other_move])
    np.testing.assert_array_equal(m11[eleven[...,0]==0],m7[eleven[...,0]==0])


def pieces(key):
    start,n = SPLITS[key]
    return [(start+i,min(PART,n-i)) for i in range(0,n,PART)]


def load_piece(root,key,start,n,recipe):
    path = root/key/f'{start}.npz'
    meta = read(path.with_suffix('.json'))
    require(meta['eval']==recipe and meta['hash']==sha(path) and meta['start']==start
            and meta['n']==n and meta['key']==key,'评测分片校验错误')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in DATA}
    lock = read(root/'freeze.json')
    validate(d,start,n,key,lock['full']['margin'],lock['blind']['margin'])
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
    return {k:np.concatenate([b[k] for b in blocks]) for k in DATA}


def init(root):
    global TOOLS
    TOOLS = tools_for(root)


def part(root,key,start,n,workers,signature):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return load_piece(root,key,start,n,signature)[1]
    t = time.monotonic()
    data = [block(TOOLS,start+i,min(WIDTH,n-i),BOARDS[key],workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([b[k] for b in data]) for k in DATA}
    validate(d,start,n,key,TOOLS[1].p['margin'],TOOLS[2].p['margin'])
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
