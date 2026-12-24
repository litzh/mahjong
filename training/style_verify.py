"""独立单路径从头重放，逐墙检查两套旧首改标记，不使用实战共享分叉。"""
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import actions, categories, proposals
from general_play import roles
from general_verify import single as single_old
from lai_collect import score
from ppo import sha
from reliable_eval import wait
from reliable_fit import observations
from reliable_verify import direct
from small_data import read, require
from style_collect import (BOARDS, BOT, SEEDS, SPEC, SPLITS, WIDTH, arrangement, dataset,
                           engines, parser, public, setup)
from style_fit import behavior, extend


def audit(root,workers,follow):
    nets,prior,models = engines(root)
    record = dict(design=setup(root))
    for seed in SEEDS:
        key = str(seed)+'/train'
        wait(root,key,follow)
        d = dataset(root,key)
        screen,ids = d['screen'],d['ids']
        start,n = SPLITS[key]
        same = (screen[:,3]>0)&(screen[:,3]==screen[:,4])
        diff = screen[:,3]!=screen[:,4]
        for j,name in enumerate(('pure','pool')):
            mask = np.isin(ids[:,9],[j+1,3])
            expected = screen[:,5:].copy()
            expected[ids[mask,0]-start] = d['out'][mask,0,1]
            for offset in [0,n-WIDTH]:
                seats,_,assignment = arrangement(start+offset,WIDTH)
                env = native.Batch(start+offset,WIDTH,workers,True,assignment,BOT)
                y,steps = direct(env,nets,prior,models,seats,name)
                np.testing.assert_array_equal(steps,screen[offset:offset+WIDTH,3+j])
                np.testing.assert_array_equal(y,expected[offset:offset+WIDTH])
        both = (screen[:,3:5]>0).all(1)
        st = dict(checked=2*WIDTH,trajectories=4*WIDTH,source=sha(root/key/'done.json'),
                  same=int(same.sum()),different=int(diff.sum()),different_times=int((both&diff).sum()),
                  pure_only=int(((screen[:,3]>0)&(screen[:,4]==0)).sum()),
                  pool_only=int(((screen[:,3]==0)&(screen[:,4]>0)).sum()),
                  neither=int((screen[:,3:5]==0).all(1).sum()),rows=len(ids),
                  sources=np.bincount(ids[:,9],minlength=6).tolist())
        require(st['same']+st['different']+st['neither']==n and
                st['sources'][1]+st['sources'][2]==st['different']+st['different_times'],
                '不一致首改未全部保留')
        record[str(seed)] = st
        print(seed,st,flush=True)
    dump(root/'sampling-check.json',record)


def predict_one(z,x,prev,learned,name):
    reader,control,style = learned[SEEDS.index(int(name[-3:]))]
    net = style if name.startswith('style') else control
    old_info = np.stack([np.column_stack(m.predict(z)[1:]) for m in prev],axis=1)
    prob = reader.predict(behavior(public(x))) if net is style else None
    return net.predict(extend(z,old_info,prob))


@torch.inference_mode()
def single(env,tools,seats,name,*,predict=predict_one,with_steps=False,on_change=None):
    nets,prior,(prev,learned),_ = tools
    steps = np.zeros(len(seats),int)
    when = np.zeros(len(seats),int)
    buf,actors,_ = env.frame()
    changes = np.full((len(seats),4),-1,int)
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1)
        act = actions(x)
        rows,alt,facts,small = [],[],[],[]
        for r,(t,s,_) in enumerate(actors):
            if s!=seats[t] or changes[t,0]>=0:
                continue
            steps[t] += 1
            if act[r,:,8].any():
                choice = env.focal_hu(t,s)
                if choice is None:
                    continue
                b,f,sm = choice
            else:
                b,f,sm = -1,[0]*25,False
            rows.append(r)
            alt.append(b)
            facts.append(f)
            small.append(int(sm))
        if rows:
            a = picks[rows]
            b = np.array(alt)
            todo = np.flatnonzero(b<0)
            if len(todo):
                sub = np.array(rows)[todo]
                b[todo] = proposals(nets,x[sub],logits[sub],picks[sub])[0]
            gap = logits[rows,a]-logits[rows,b]
            f = np.array(facts)
            old = prior.choices(x[rows],a,b,gap,f)
            z = observations(x[rows],a,b,gap,f,old)
            _,pred,std = predict(z,x[rows],prev,learned,name)
            for i in np.flatnonzero(pred>SPEC['penalty']*std):
                r = rows[i]
                t = actors[r][0]
                when[t] = steps[t]
                if on_change is not None:
                    on_change(t,steps[t],act[r,a[i]],act[r,b[i]],pred[i],std[i])
                picks[r] = b[i]
                changes[t] = [categories(act[r:r+1])[0],act[r,a[i],:10].argmax(),
                              act[r,b[i],:10].argmax(),small[i]]
        buf,actors,_ = env.step(picks.tolist())
    end = np.array([score(r,s)[:6] for r,s in zip(env.lai_results(),seats,strict=True)])
    return (end,changes,when) if with_steps else (end,changes)


def coverage(root):
    """补查两类单张杠补备选。与评测结果分开保存，不进入学习流程。"""
    out = dict(design=setup(root),freeze=sha(root/'freeze.json'))
    for seed in SEEDS:
        record = {}
        for split in ['train','cal']:
            key = f'{seed}/{split}'
            d = dataset(root,key)
            ids = d['ids']
            moves = actions(d['obs'])[np.arange(len(ids))[:,None],ids[:,4:6],:10].argmax(2)
            record[split] = dict(source=sha(root/key/'done.json'),rows=len(ids))
            for k,name in enumerate(['to_discard','no_draw']):
                match = (moves[:,0]==2)&(moves[:,1]==k)
                record[split][name] = dict(count=int(match.sum()),
                    sources=np.bincount(ids[match,9],minlength=6).tolist())
        out[str(seed)] = record
    dump(root/'coverage.json',out)


def verify(root,workers,follow):
    import style_play
    verify_paths(root,workers,follow,style_play,single,
                 lambda y: (y[:,:,6:12:2]!=y[:,:,7:12:2]).any(2))


def verify_paths(root,workers,follow,arena,simulate,differ):
    """以各代独立的推理函数重打，不使用评测的共享分支。"""
    tools = arena.tools_for(root)
    nets,prior,(prev,_),seven = tools
    require(read(root/'evaluation.json')==arena.plan(root),'对照来源不一致')
    checks = {}
    for key,opp in arena.BOARDS.items():
        wait(root,key,follow)
        t = time.monotonic()
        d = arena.results(root,key)
        n,count,extra = 12,0,0
        for offset in [0,len(d['walls'])-n]:
            start = int(d['walls'][offset])
            for seat in range(4):
                seats = np.full(n,seat)
                roots = [(start+i,seat) for i in range(n)]
                for j,name in enumerate(arena.POLICIES):
                    env = native.Batch(start,n,workers,name!='l2',roles(n,seat,opp,name=='l2'),arena.BOT)
                    if name=='l2':
                        end = np.array([score(r,seat)[:6] for r in env.lai_results()])
                    elif name in ('a','m7','m11','m12'):
                        end = single_old((nets,prior,None,seven),env,roots,name)
                    elif name in ('pure','pool'):
                        end,_ = direct(env,nets,prior,prev,seats,name)
                    else:
                        end,c = simulate(env,tools,seats,name)
                        np.testing.assert_array_equal(c,d['changes'][offset:offset+n,seat,arena.CHOOSERS.index(name)])
                    np.testing.assert_array_equal(end,d['results'][offset:offset+n,seat,j],
                                                  err_msg=f'{key} {seat} {name}')
                    count += n
        if key=='test':
            y = d['results'][:,:,:,0]
            dis = differ(y)
            ii,ss = np.where(dis)
            ix = np.linspace(0,len(ii)-1,min(96,len(ii)),dtype=int)
            rows,seats = ii[ix],ss[ix]
            roots = [(int(d['walls'][r]),int(s)) for r,s in zip(rows,seats,strict=True)]
            if roots:
                for name in arena.NEW:
                    end,c = simulate(native.Batch.focal(roots,workers,arena.BOT),tools,seats,name)
                    np.testing.assert_array_equal(end,d['results'][rows,seats,arena.POLICIES.index(name)])
                    np.testing.assert_array_equal(c,d['changes'][rows,seats,arena.CHOOSERS.index(name)])
                    extra += len(rows)
        checks[key] = dict(source=sha(root/key/'done.json'),endpoints=count,extra=extra,
                           seconds=time.monotonic()-t)
        print(key,checks[key],flush=True)
    dump(root/'verification.json',dict(checks=checks,eval=sha(root/'evaluation.json'),
                                     sampling=sha(root/'sampling-check.json')))


if __name__=='__main__':
    torch.set_num_threads(1)
    p = parser()
    p.add_argument('--sampling',action='store_true')
    p.add_argument('--coverage',action='store_true')
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    if args.coverage:
        coverage(args.root)
    else:
        (audit if args.sampling else verify)(args.root,args.workers,args.follow)
