"""M9 重放 M8 训练起点及新增三癞起点。原墙与每面未来重排墙各自复制两支。"""
import time

import numpy as np
import torch

from bridge import INPUT,native,dump
from lai_collect import BOT,FIELDS,SPLITS,BatchPolicy,opportunities,score
from lai_data import dataset,opportunities as reachable
from ppo import sha
from small_data import read,require
from value_walls import WALLS,FUTURE,REPEATS,parser,setup,save

BATCH = 48
PART = BATCH*4


@torch.inference_mode()
def continuations(model,roots,workers,reps,seed=FUTURE):
    n=len(roots)
    env=native.Batch.focal(roots,workers,BOT)
    ids=np.full((n,7),-1,np.int64)
    ids[:,:2]=roots
    obs=np.zeros((n,INPUT),np.uint8)
    extra=np.zeros((n,9),np.float32)
    indices={}
    buf,actors,_=env.frame()
    while actors:
        x=np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits=model(torch.from_numpy(x))[0].numpy()
        picks=logits.argmax(1).tolist()
        more=[]
        for row,k,g in opportunities(x,picks,logits):
            t,s,_=actors[row]
            if t>=n or t in indices:
                continue
            require(roots[t][1]==s,"复原座位错误")
            first,rev,facts=env.repeat_lai(t,k,g,seed,reps)
            ids[t,2:]=[rev,k,g,int(picks[row]==k),0]
            obs[t]=x[row]
            extra[t]=[*facts,logits[row,k]-logits[row,g]]
            indices[t]=[t,*range(first,first+2*reps-1)]
            picks[row]=g
            more.extend([k]+[g,k]*(reps-1))
        buf,actors,_=env.step(picks+more)
    results=env.lai_results()
    require(len(results)==n+len(indices)*(2*reps-1),"分支数异常")
    out=np.zeros((n,reps,2,len(FIELDS)),np.int64)
    for i,(_,s) in enumerate(roots):
        if i in indices:
            out[i]=np.array([score(results[j],s) for j in indices[i]]).reshape(reps,2,-1)
        else:
            out[i,:,:]=score(results[i],s)
    return dict(ids=ids,obs=obs,extra=extra,out=out)


def source(eight,parent,seven,a,workers):
    original,stats=dataset(eight,'train',parent,seven,a)
    mask=reachable(original)
    d={k:v[mask] for k,v in original.items() if k!='l2'}
    hits=set(map(tuple,native.rare_roots(SPLITS['train'][0],stats['walls'],workers)))
    return d, hits


def collect(root,parent,seven,eight,workers,keys):
    a,_=setup(root,parent,seven,eight)
    model=BatchPolicy(a)
    for key in keys:
        folder=root/key
        folder.mkdir(exist_ok=True)
        t=time.monotonic()
        if key=='base':
            original,hits=source(eight,parent,seven,a,workers)
            roots=[tuple(row) for row in original['ids'][:,:2].tolist()]
        else:
            start,n=WALLS[key]
            roots=native.rare_roots(start,n,workers)
            require(len(roots)>0 and roots==sorted(set(roots)),"起手多癞种子错误")
            hits=set(roots)
        screening=time.monotonic()-t
        reps=1 if key=='rare_test' else REPEATS
        total=0.
        hashes={}
        print(key,len(roots),'roots',reps,'paired runs each',flush=True)
        for offset in range(0,len(roots),PART):
            path=folder/f'{offset:05d}.npz'
            rows=roots[offset:offset+PART]
            if not path.exists():
                t=time.monotonic()
                blocks=[continuations(model,rows[j:j+BATCH],workers,reps)
                        for j in range(0,len(rows),BATCH)]
                d={k:np.concatenate([p[k] for p in blocks]) for k in blocks[0]}
                save(path,**d,initial=np.array([p in hits for p in rows]),
                     seconds=time.monotonic()-t)
            hashes[path.name]=sha(path)
            with np.load(path) as z:
                total+=float(z['seconds'])
                np.testing.assert_array_equal(z['ids'][:,:2],rows)
            print(key,offset+len(rows),len(roots),round(total,1),flush=True)
        dump(folder/'done.json',dict(roots=len(roots),screening=screening,reps=reps,
              workers=workers,seconds=total,hashes=hashes))


if __name__=='__main__':
    p=parser()
    p.add_argument('keys',nargs='+',choices=['base','rare','rare_test'])
    p.add_argument('--workers',type=int,default=8)
    args=p.parse_args()
    collect(args.root,args.parent,args.seven,args.eight,args.workers,args.keys)
