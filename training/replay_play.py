"""M15：19 个确定性策略在相同新墙轮换四座，沿共同动作共享引擎路径。"""
import time

import numpy as np
import torch

from bridge import dump
from ppo import sha
from reliable_fit import observations
from reliable_play import KEYS, estimates, play, reference
from replay_collect import (ARMS, BOARDS, BOT, FUTURE, PARENTS, SEEDS, SPEC, SPLITS,
                            execute, parser, pieces, public, setup)
from replay_fit import features, load
from small_data import read, require
from style_fit import behavior, extend
from style_play import (plan as plan14, portion, tools_for as tools14, validate as validate14)
from value_walls import save

WIDTH = 96
TEACHERS = ['style'+str(s) for s in PARENTS]
NEW = [k+str(s) for s in SEEDS for k in ARMS]
CHOOSERS = ['m12','pure','pool',*TEACHERS,*NEW]
POLICIES = ['a','m7','m11',*CHOOSERS,'l2']
BASES = ['a','m7','m11','m12','pure','pool','m14','l2']


def plan(root):
    prev = root.parent/'m14-01'
    require(read(prev/'evaluation.json')==plan14(prev),'旧对照变化')
    require(WIDTH*(4+len(CHOOSERS))<=2048,'分支上限过小')
    return dict(schema='m15-play-v1',design=setup(root),freeze=sha(root/'freeze.json'),
                m14=sha(prev/'evaluation.json'),policies=POLICIES,choosers=CHOOSERS,
                boards=BOARDS,width=WIDTH,bot=BOT)


def tools_for(root):
    nets,prior,(old,parent),seven = tools14(root.parent/'m14-01')
    return nets,prior,(old,(parent,load(root))),seven


def predict(models,x,a,b,gap,facts,prior):
    old,(parent,learned) = models
    orig,take = estimates(old,x,a,b,gap,facts,prior)
    data = observations(x,a,b,gap,facts,prior)
    signals = behavior(public(x))
    before,after = [],[]
    for (_,_,teacher),(reader,gates) in zip(parent,learned,strict=True):
        prob = reader.predict(signals)
        _,p,u = teacher.predict(extend(data,orig[:,1:3,:2],prob))
        before.append(np.column_stack([p,u,prob[:,1],prior]))
        z = features(data,prob)
        for model in gates:
            _,p,u = model.predict(z)
            after.append(np.column_stack([p,u,prob[:,1],prior]))
    values = np.concatenate([orig[:,:3],np.stack(before+after,axis=1)],axis=1)
    pick = values[:,:,0]>SPEC['penalty']*values[:,:,1]
    pick[:,:3] = take[:,:3]
    return values,pick


def block(tools,start,n,opp,workers):
    seats = [play(tools,start,n,s,opp,workers,choosers=CHOOSERS,predict=predict,
                  bot=BOT,future=FUTURE) for s in range(4)]
    d = {k:np.stack([v[k] for v in seats],axis=1) for k in seats[0]}
    d['walls'] = np.arange(start,start+n)
    ref = reference(start,n,opp,workers,BOT)
    d['results'] = np.concatenate([d['results'],ref[:,:,None,:]],axis=2)
    return d


def validate(d,start,n,key):
    validate14(d,start,n,key,POLICIES,CHOOSERS)


def results(root,key):
    require(read(root/'evaluation.json')==plan(root),'评测计划变化')
    sig = sha(root/'evaluation.json')
    st = read(root/key/'done.json')
    require(st['design']==sig and st['n']==SPLITS[key][1] and st['mode']=='play','评测未完成')
    blocks = []
    for start,n in pieces(key):
        d,m = portion(root,key,start,n,sig,validate)
        require(m==st['parts'][str(start)],'评测索引变化')
        blocks.append(d)
    return {k:np.concatenate([v[k] for v in blocks]) for k in KEYS}


def init(root):
    global TOOLS
    torch.set_num_threads(1)
    TOOLS = tools_for(root)


def part(root,key,start,n,workers,sig):
    path = root/key/f'{start}.npz'
    if path.with_suffix('.json').exists():
        return portion(root,key,start,n,sig,validate)[1]
    t = time.monotonic()
    data = [block(TOOLS,start+i,min(WIDTH,n-i),BOARDS[key],workers) for i in range(0,n,WIDTH)]
    d = {k:np.concatenate([v[k] for v in data]) for k in KEYS}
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
    execute(args,init,part,sha(path),'play',pieces)
