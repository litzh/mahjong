"""独立实打复核每个策略。每次只走一条路径，不请求任何反事实结果。"""
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import actions, proposals
from general_verify import single as old_single
from lai_collect import score
from ppo import sha
from reliable_collect import (ARMS,BOT,SPLITS,THRESHOLD,dataset,layout,parser,tools_for)
from reliable_eval import wait
from reliable_fit import SPEC, observations
from reliable_play import BOARDS, POLICIES, load_results, load_tools, plan, roles
from small_data import read, require


@torch.inference_mode()
def direct(env,nets,prior,new,seats,name):
    used = np.zeros(len(seats),int)
    steps = np.zeros(len(seats),int)
    buf,actors,_ = env.frame()
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1)
        act = actions(x)
        rows,alt,facts = [],[],[]
        for r,(t,s,n) in enumerate(actors):
            if s!=seats[t] or used[t]:
                continue
            steps[t] += 1
            if act[r,:,8].any():
                opt = env.focal_hu(t,s)
                if opt:
                    rows.append(r)
                    alt.append(opt[0])
                    facts.append(opt[1])
            else:
                rows.append(r)
                alt.append(-1)
                facts.append([0]*25)
        if rows:
            a = picks[rows]
            b = np.array(alt)
            j = np.flatnonzero(b<0)
            if len(j):
                sub = np.array(rows)[j]
                b[j] = proposals(nets,x[sub],logits[sub],picks[sub])[0]
            gap = logits[rows,a]-logits[rows,b]
            f = np.array(facts)
            prev = prior.choices(x[rows],a,b,gap,f)
            if name=='m12':
                choose = prev>THRESHOLD
            else:
                raw,value,std = new[ARMS.index(name.split('_')[0])].predict(
                    observations(x[rows],a,b,gap,f,prev))
                if name.endswith('_raw'):
                    choose = raw>0
                elif name.endswith('_cal'):
                    choose = value>0
                else:
                    choose = value>SPEC['penalty']*std
            for i in np.flatnonzero(choose):
                r = rows[i]
                t = actors[r][0]
                picks[r] = b[i]
                used[t] = steps[t]
        buf,actors,_ = env.step(picks.tolist())
    end = np.array([score(r,s)[:6] for r,s in zip(env.lai_results(),seats,strict=True)])
    return end,used


def audit_sampling(root,workers):
    nets,prior = tools_for(root)
    report = {}
    for arm in ARMS:
        d = dataset(root,arm,'train')
        ids,screen = d['ids'],d['screen']
        start = SPLITS['train'][0]
        m = ids[:,9]==0
        require((screen[:,3]>0).sum()==m.sum(),'首改采样存在截断，须单列')
        require(len(np.unique(ids[m,0]))==m.sum(),'重复首改')
        expected = screen[:,4:].copy()
        expected[ids[m,0]-start] = d['out'][m,0,1]
        for offset in [0,len(screen)-256]:
            seats,_,assignment = layout(start+offset,256,arm)
            env = native.Batch(start+offset,256,workers,True,assignment,BOT)
            actual,steps = direct(env,nets,prior,None,seats,'m12')
            np.testing.assert_array_equal(steps,screen[offset:offset+256,3])
            np.testing.assert_array_equal(actual,expected[offset:offset+256])
        report[arm] = dict(checked=512,hits=int(m.sum()),roots=len(ids),
                            selected_tables=np.bincount(ids[:,10],minlength=4).tolist(),
                            wall_tables=np.bincount(screen[:,1],minlength=4).tolist(),
                            hash=sha(root/arm/'train/done.json'))
    dump(root/'sampling-check.json',report)
    print('sampling',report,flush=True)


def verify(root,workers,follow):
    tools = load_tools(root)
    nets,prior,new,seven = tools
    require(read(root/'evaluation.json')==plan(root),'评测来源不符')
    checks = {}
    for key,opp in BOARDS.items():
        wait(root,key,follow)
        t = time.monotonic()
        d = load_results(root,key)
        y = d['results']
        count = 0
        n = 12
        for offset in [0,len(y)-n]:
            start = int(d['walls'][offset])
            for seat in range(4):
                roots = [(start+i,seat) for i in range(n)]
                for j,name in enumerate(POLICIES):
                    env = native.Batch(start,n,workers,name!='l2',roles(n,seat,opp,name=='l2'),BOT)
                    if name=='l2':
                        end = np.array([score(r,seat)[:6] for r in env.lai_results()])
                    elif name in ('a','m7','m11','m12'):
                        end = old_single((nets,prior,None,seven),env,roots,name)
                    else:
                        end,_ = direct(env,nets,prior,new,np.full(n,seat),name)
                    np.testing.assert_array_equal(end,y[offset:offset+n,seat,j],err_msg=f'{key} {seat} {name}')
                    count += n
        extra = 0
        if key=='test':
            mask = (y[:,:,4,0]!=y[:,:,5,0]) | (d['prior_flags'][:,:,1])
            ii,ss = np.where(mask)
            ix = np.linspace(0,len(ii)-1,min(192,len(ii)),dtype=int)
            for i in range(0,len(ix),96):
                rows,seats = ii[ix[i:i+96]],ss[ix[i:i+96]]
                roots = [(int(d['walls'][r]),int(s)) for r,s in zip(rows,seats,strict=True)]
                for name in ARMS:
                    actual,_ = direct(native.Batch.focal(roots,workers,BOT),nets,prior,new,seats,name)
                    np.testing.assert_array_equal(actual,y[rows,seats,POLICIES.index(name)])
                    extra += len(rows)
        checks[key] = dict(source=sha(root/key/'done.json'),endpoints=count,extra=extra,
                           seconds=time.monotonic()-t)
        print(key,checks[key],flush=True)
    dump(root/'verification.json',dict(checks=checks,eval=sha(root/'evaluation.json'),
                                     sampling=sha(root/'sampling-check.json')))


if __name__=='__main__':
    p = parser()
    p.add_argument('--sampling',action='store_true')
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    if args.sampling:
        audit_sampling(args.root,args.workers)
    else:
        verify(args.root,args.workers,args.follow)
