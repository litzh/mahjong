"""M10 从真实发牌复原决策点。每次余墙重排保留两首步和各自的 M7 开关。"""
import time
import numpy as np
import torch

from bridge import ACTION,INPUT,MAX_ACTIONS,STATE,dump,native
from lai_collect import BOT,FIELDS,BatchPolicy,opportunities,score
from ppo import sha
from small_data import read,require
from three_walls import BATCH,FUTURE,GROUPS,PART,parser,save,setup


def roots_for(key,workers):
    start,count,amount,_=GROUPS[key]
    roots=[]
    for i in range(0,count,524288):
        batch=native.rare_roots(start+i,min(524288,count-i),workers,amount)
        roots.extend((w,s) for w,s in batch if native.opening_lai(w,s)==amount)
    require(len(roots)>0 and roots==sorted(set(roots)),"起手筛选异常")
    return roots


@torch.inference_mode()
def repeated(model,seven,roots,workers,reps,*,future=FUTURE):
    n=len(roots)
    require(1<=reps<=32 and n*reps*2<=1024,"续打副本越界")
    env=native.Batch.focal(roots,workers,BOT)
    ids=np.full((n,7),-1,np.int64)
    ids[:,:2]=roots
    obs=np.zeros((n,INPUT),np.uint8)
    extra=np.zeros((n,9),np.float32)
    indices={}
    passed={}
    immediate={}
    buf,actors,_=env.frame()
    while actors:
        x=np.frombuffer(buf,np.uint8).reshape(-1,INPUT).copy()
        logits=model(torch.from_numpy(x))[0].numpy()
        picks=logits.argmax(1).tolist()
        act=x[:,STATE:].reshape(-1,MAX_ACTIONS,ACTION)
        for row in np.flatnonzero(act[np.arange(len(x)),picks,8]):
            t,s,_=actors[row]
            if t in passed:
                continue
            option=env.small_option(t)
            if option and seven(option[2]):
                rev,alternative,_=option
                immediate[t]=score((*env.immediate(t),False,False,-1),s)
                passed[t]=rev
                picks[row]=alternative
        more=[]
        for row,k,g in opportunities(x,picks,logits):
            t,s,_=actors[row]
            if t>=n or t in indices:
                continue
            require(roots[t][1]==s,"目标座位变化")
            first,rev,facts=env.repeat_lai(t,k,g,future,reps)
            ids[t,2:]=[rev,k,g,int(picks[row]==k),int(t in passed)]
            obs[t]=x[row]
            extra[t]=[*facts,logits[row,k]-logits[row,g]]
            indices[t]=[t,*range(first,first+2*reps-1)]
            if t in passed:
                for j in indices[t][1:]:
                    passed[j],immediate[j]=passed[t],immediate[t]
            picks[row]=g
            more.extend([k]+[g,k]*(reps-1))
        buf,actors,_=env.step(picks+more)
    results=env.lai_results()
    require(len(results)==n+len(indices)*(2*reps-1),"配对数异常")
    # 轴依次为起点、未来、杠/留、关闭/开启 M7、结算。
    out=np.zeros((n,reps,2,2,len(FIELDS)),np.int64)
    for i,(_,seat) in enumerate(roots):
        records=[]
        for j in indices.get(i,[i]):
            end=score(results[j],seat,passed.get(j,-1))
            records.append((immediate.get(j,end),end))
        out[i]=np.array(records).reshape(reps,2,2,-1) if i in indices else records[0]
    return dict(ids=ids,obs=obs,extra=extra,out=out)


def collect(args,key):
    model,seven=setup(args)
    model=BatchPolicy(model)
    t=time.monotonic()
    roots=roots_for(key,args.workers)
    screening=time.monotonic()-t
    reps=GROUPS[key][-1]
    folder=args.root/key
    folder.mkdir(exist_ok=True)
    hashes={}
    total=0.
    design=sha(args.root/'design.json')
    print(key,len(roots),reps,'pairs',flush=True)
    for i in range(0,len(roots),PART):
        path=folder/f'{i:05d}.npz'
        rows=roots[i:i+PART]
        if not path.exists():
            t=time.monotonic()
            blocks=[repeated(model,seven,rows[j:j+BATCH],args.workers,reps)
                    for j in range(0,len(rows),BATCH)]
            save(path,**{k:np.concatenate([b[k] for b in blocks]) for k in blocks[0]},
                 seconds=time.monotonic()-t,design=design)
        with np.load(path) as z:
            require(str(z['design'])==design,"采集方案变化")
            np.testing.assert_array_equal(z['ids'][:,:2],rows)
            total+=float(z['seconds'])
        hashes[path.name]=sha(path)
        print(key,i+len(rows),len(roots),round(total,1),flush=True)
    dump(folder/'done.json',dict(roots=len(roots),reps=reps,workers=args.workers,hashes=hashes,
                                 seconds=total,screening=screening,design=design))


if __name__=='__main__':
    p=parser()
    p.add_argument('keys',nargs='+',choices=list(GROUPS))
    p.add_argument('--workers',type=int,default=8)
    args=p.parse_args()
    for key in args.keys:
        collect(args,key)
