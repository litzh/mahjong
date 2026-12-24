"""单路径实打复核。每次运行一个策略，不调用 repeat_pair，也不获取备选终局。"""
import time

import numpy as np
import torch

from bridge import INPUT, dump, native
from general_collect import BOT, actions, parser, proposals
from general_play import BOARDS, POLICIES, load_results, plan, roles, tools_for
from lai_collect import opportunities, score
from ppo import sha
from simple_walls import rule
from small_data import read, require


@torch.inference_mode()
def single(tools, env, roots, name):
    nets,full,blind,seven = tools
    model = blind if name=='blind_hu' else full
    used = set()
    tried = set()
    buf, actors, _ = env.frame()
    while actors:
        x = np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits = nets[0](torch.from_numpy(x))[0].numpy()
        picks = logits.argmax(1)
        hu = actions(x)[np.arange(len(x)),picks,8]>0
        if name in ('m7','m11'):
            for r in np.flatnonzero(hu):
                t = actors[r][0]
                if t in used:
                    continue
                opt = env.small_option(t)
                if opt and seven(opt[2]):
                    picks[r] = opt[1]
                    used.add(t)
            if name=='m11':
                for r,k,g in opportunities(x,picks,logits):
                    t = actors[r][0]
                    if t in tried:
                        continue
                    tried.add(t)
                    initial = native.opening_lai(*roots[t])
                    picks[r] = k if rule(x[r],k,g,[logits[r,k]-logits[r,g]],initial) else g
        elif name!='a':
            rows, alt, facts = [],[],[]
            for r,(t,seat,n) in enumerate(actors):
                if t in used:
                    continue
                if hu[r] and name!='nonhu':
                    opt = env.general_hu(t)
                    if opt:
                        rows.append(r)
                        alt.append(opt[0])
                        facts.append(opt[1])
                elif not hu[r] and name in ('m12','nonhu'):
                    rows.append(r)
                    alt.append(-1)
                    facts.append([0]*25)
            if rows:
                a = picks[rows]
                b = np.array(alt)
                todo = np.flatnonzero(b<0)
                if len(todo):
                    sub = np.array(rows)[todo]
                    b[todo] = proposals(nets,x[sub],logits[sub],picks[sub])[0]
                v = model.choices(x[rows],a,b,logits[rows,a]-logits[rows,b],np.array(facts))
                for i in np.flatnonzero(v>model.p['margin']):
                    r = rows[i]
                    used.add(actors[r][0])
                    picks[r] = b[i]
        buf,actors,_ = env.step(picks.tolist())
    return np.array([score(result,s)[:6] for result,(_,s) in zip(env.lai_results(),roots,strict=True)])


def run(root,workers,follow=False):
    t = time.monotonic()
    tools = tools_for(root)
    require(read(root/'evaluation.json')==plan(root), '对照配置变化')
    checks = {}
    for key,opp in BOARDS.items():
        if follow:
            since = time.monotonic()
            while not (root/key/'done.json').exists():
                require(time.monotonic()-since<1800,'等待正式评测超时')
                time.sleep(4)
        d = load_results(root,key)
        walls,y = d['walls'],d['results']
        n = 16
        count = 0
        for offset in (0,len(walls)-n):
            start = int(walls[offset])
            for seat in range(4):
                roots = [(start+i,seat) for i in range(n)]
                for j,name in enumerate(POLICIES):
                    if name=='l2':
                        env = native.Batch(start,n,workers,False,roles(n,seat,opp,True),BOT)
                        end = np.array([score(r,seat)[:6] for r in env.lai_results()])
                    else:
                        env = native.Batch(start,n,workers,True,roles(n,seat,opp),BOT)
                        end = single(tools,env,roots,name)
                    np.testing.assert_array_equal(end,y[offset:offset+n,seat,j],
                        err_msg=f'{key} / {seat} / {name} / {start}')
                    count += len(roots)
        extra = {}
        if key=='test':
            changed = (d['change'][:,:,0]>=0)&(d['change'][:,:,0]!=3)
            masks = dict(m11=d['eleven'][:,:,0]>0,
                         m12=(changed&(d['hu'][:,:,4]>0))|(d['change'][:,:,0]==3),
                         hu=d['hu'][:,:,4]!=d['hu'][:,:,5],
                         blind_hu=d['hu'][:,:,4]!=d['hu'][:,:,5])
            for name,mask in masks.items():
                rows,seats = np.where(mask)
                if len(rows)>256:
                    take = np.linspace(0,len(rows)-1,256,dtype=int)
                    rows,seats = rows[take],seats[take]
                extra[name] = len(rows)
                for i in range(0,len(rows),96):
                    ix,ss = rows[i:i+96],seats[i:i+96]
                    roots = [(int(walls[r]),int(s)) for r,s in zip(ix,ss,strict=True)]
                    actual = single(tools,native.Batch.focal(roots,workers,BOT),roots,name)
                    np.testing.assert_array_equal(actual,y[ix,ss,POLICIES.index(name)],err_msg=name)
        checks[key] = dict(source=sha(root/key/'done.json'),endpoints=count,extra=extra)
        print(key,checks[key],flush=True)
    dump(root/'verification.json',dict(evaluation=sha(root/'evaluation.json'),
                                     checks=checks,seconds=time.monotonic()-t))


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    run(args.root,args.workers,args.follow)
