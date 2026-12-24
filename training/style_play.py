"""M14 同墙同座，在完整对局中独立执行每个种子。相同前缀及相同备选只模拟一次。"""
import time

import numpy as np
import torch

from bridge import dump
from ppo import sha
from reliable_collect import THRESHOLD
from reliable_fit import observations
from reliable_play import (KEYS, WIDTH, estimates, load_tools as previous, plan as prior_plan,
                           play, reference)
from small_data import read, require
from style_collect import (BOARDS, BOT, FUTURE, SEEDS, SPEC, SPLITS, TAGS, execute,
                           parser, pieces, public, setup)
from style_fit import behavior, extend, load
from value_walls import save

NEW = [f'{k}{s}' for s in SEEDS for k in TAGS]
CHOOSERS = ['m12','pure','pool',*NEW]
POLICIES = ['a','m7','m11',*CHOOSERS,'l2']
BASES = ['a','m7','m11','m12','pure','pool','l2']


def plan(root):
    prev = root.parent/'m13-01'
    require(prior_plan(prev)==read(prev/'evaluation.json'),'旧对照变动')
    return dict(schema='m14-play-v1',design=setup(root),freeze=sha(root/'freeze.json'),
                m13=sha(prev/'evaluation.json'),policies=POLICIES,choosers=CHOOSERS,
                boards=BOARDS,width=WIDTH,bot=BOT)


def tools_for(root):
    nets,prior,old,seven = previous(root.parent/'m13-01')
    return nets,prior,(old,load(root)),seven


def predict(models,x,a,b,gap,facts,prior):
    old,new = models
    orig,take = estimates(old,x,a,b,gap,facts,prior)
    shared = observations(x,a,b,gap,facts,prior)
    signals = behavior(public(x))
    features = orig[:,1:3,:2]
    base = extend(shared,features,None)
    forecasts = [orig[:,:3]]
    for reader,control,style in new:
        prob = reader.predict(signals)
        for net,data in [(control,base),(style,extend(shared,features,prob))]:
            _,p,u = net.predict(data)
            # 第三、四列记录当时识别的弱桌概率和 M12 的预测，只用于诊断。
            forecasts.append(np.column_stack([p,u,prob[:,1],prior])[:,None,:])
    forecasts = np.concatenate(forecasts,axis=1)
    chosen = forecasts[:,:,0]>SPEC['penalty']*forecasts[:,:,1]
    chosen[:,:3] = take[:,:3]
    return forecasts,chosen


def block(tools,start,n,opp,workers):
    seats = [play(tools,start,n,s,opp,workers,choosers=CHOOSERS,predict=predict,
                  bot=BOT,future=FUTURE) for s in range(4)]
    d = {k:np.stack([v[k] for v in seats],axis=1) for k in seats[0]}
    d['walls'] = np.arange(start,start+n)
    ref = reference(start,n,opp,workers,BOT)
    d['results'] = np.concatenate([d['results'],ref[:,:,None,:]],axis=2)
    return d


def validate(d,start,n,key,policies=POLICIES,choosers=CHOOSERS):
    w,y,c,p,flags = (d[k] for k in KEYS)
    np.testing.assert_array_equal(w,np.arange(start,start+n))
    require(y.shape==(n,4,len(policies),6) and c.shape==p.shape==(n,4,len(choosers),4)
            and flags.shape==(n,4,2),'评测形状错误')
    require(np.isfinite(p).all() and np.isin(y[...,1:],[0,1]).all() and
            (y[...,2:5]<=y[...,1:2]).all(),'评测结算错误')
    if key=='test':
        require((y[:,:,-1,0].sum(1)==0).all() and (y[:,:,-1,1].sum(1)<=1).all(),'L2 不守恒')
    np.testing.assert_array_equal(y[:,:,1][~flags[:,:,0]],y[:,:,0][~flags[:,:,0]])
    np.testing.assert_array_equal(y[:,:,2][~flags[:,:,1]],y[:,:,1][~flags[:,:,1]])
    require(np.isin(c[...,0],[-1,0,1,2,3]).all() and (p[...,1]>=0).all() and
            ((p[:,:,3:,2]>=0)&(p[:,:,3:,2]<=1)).all(),'改打记录异常')
    mask = c[...,0]>=0
    require((p[...,0][mask]>SPEC['penalty']*p[...,1][mask]).all()
            and ((p[:,:,0,0]>THRESHOLD)==mask[:,:,0]).all() and (p[~mask]==0).all(),
            '改打门槛不符')
    expected = np.broadcast_to(y[:,:,:1],y[:,:,3:-1].shape)
    np.testing.assert_array_equal(y[:,:,3:-1][~mask],expected[~mask])


def portion(root,key,start,n,sig,check=validate):
    path = root/key/f'{start}.npz'
    meta = read(path.with_suffix('.json'))
    require(meta['design']==sig and meta['hash']==sha(path) and meta['start']==start
            and meta['n']==n and meta['key']==key,'评测分片变化')
    with np.load(path,allow_pickle=False) as z:
        d = {k:z[k] for k in KEYS}
    check(d,start,n,key)
    return d,meta


def results(root,key):
    require(read(root/'evaluation.json')==plan(root),'评测计划变化')
    sig = sha(root/'evaluation.json')
    st = read(root/key/'done.json')
    require(st['design']==sig and st['n']==SPLITS[key][1] and st['mode']=='play','评测未完成')
    blocks = []
    for start,n in pieces(key):
        d,meta = portion(root,key,start,n,sig)
        require(meta==st['parts'][str(start)],'索引变化')
        blocks.append(d)
    return {k:np.concatenate([v[k] for v in blocks]) for k in KEYS}


def init(root):
    global TOOLS
    torch.set_num_threads(1)
    TOOLS = tools_for(root)


def part(root,key,start,n,workers,sig):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return portion(root,key,start,n,sig)[1]
    t = time.monotonic()
    data = [block(TOOLS,start+i,min(WIDTH,n-i),BOARDS[key],workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([b[k] for b in data]) for k in KEYS}
    validate(d,start,n,key)
    save(path,**d)
    m = dict(design=sig,key=key,start=start,n=n,hash=sha(path),workers=workers,
             rows=4*n,seconds=time.monotonic()-t)
    dump(path.with_suffix('.json'),m)
    return m


if __name__=='__main__':
    p = parser()
    p.add_argument('splits',nargs='+',choices=BOARDS)
    args = p.parse_args()
    path = args.root/'evaluation.json'
    recipe = plan(args.root)
    if not path.exists():
        dump(path,recipe)
    require(read(path)==recipe,'评测计划不一致')
    execute(args,init,part,sha(path),'play')
