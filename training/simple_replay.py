"""M11 例外研究。只按选择前信息采样，原墙和后续 31 个未来各自配对。"""
import time
import numpy as np

from bridge import dump,native
from ppo import sha
from simple_walls import FUTURE,START,WALLS,files,parser,read_piece,save,setup,spans
from small_data import read,require
from three_collect import repeated
from three_data import check
from three_walls import opening
from value_data import lai_count

EXTRA_START=160000001
EXTRA_COUNT=2097152
SCREEN=512
N=32
COLS=('ids','obs','extra','out')


def gather(model,seven,roots,workers,reps):
    width=min(96,512//reps)
    batches=[repeated(model,seven,roots[i:i+width],workers,reps,future=FUTURE)
             for i in range(0,len(roots),width)]
    return {k:np.concatenate([b[k] for b in batches]) for k in COLS}


def rare(d):
    mask=d['ids'][:,:,2]>=0
    match=np.zeros_like(mask)
    match[mask]=lai_count(d['obs'][mask])>=3
    return {k:d[k][match] for k in COLS}


def extra_mask(d):
    return (d['ids'][:,2]>=0)&(lai_count(d['obs'])==3)&(d['obs'][:,681]>0)


def replay(d,a,seven,workers):
    ids=d['ids']
    if not len(ids):
        return dict(**{k:d[k] for k in COLS[:-1]},out=np.empty((0,N,2,2,7),np.int64))
    roots=list(map(tuple,ids[:,:2].tolist()))
    result=gather(a,seven,roots,workers,N)
    for k in ('ids','obs'):
        np.testing.assert_array_equal(result[k],d[k])
    np.testing.assert_allclose(result['extra'],d['extra'],atol=1e-4,rtol=1e-5)
    np.testing.assert_array_equal(result['out'][:,0],d['out'])
    for s in range(4):
        take=ids[:,1]==s
        if take.any():
            check({k:v[take] for k,v in result.items()},[r for r in roots if r[1]==s],N,a)
    return result


def write(root,folder,name,d,origin,a,seven,workers):
    path=folder/(name+'.npz')
    meta=folder/(name+'.json')
    if meta.exists():
        st=read(meta)
        require(st['origin']==origin and st['rule']==sha(root/'rule.json')
                and st['hash']==sha(path) and st['rows']==len(d['ids']),"续打档案变化")
    else:
        t=time.monotonic()
        data=replay(d,a,seven,workers)
        save(path,**data)
        st=dict(rule=sha(root/'rule.json'),origin=origin,rows=len(d['ids']),hash=sha(path),
                seconds=time.monotonic()-t)
        dump(meta,st)
    return st


def complete(folder,records):
    info=dict(rows=sum(v['rows'] for v in records.values()),records=records,
              seconds=sum(v['seconds'] for v in records.values()))
    dump(folder/'done.json',info)
    print(folder.name,info['rows'],round(info['seconds'],1),flush=True)


def natural(args,a,seven):
    root=args.root
    folder=root/'future'
    folder.mkdir(exist_ok=True)
    pending=dict(spans())
    records={}
    since=time.monotonic()
    while pending:
        ready=[i for i in pending if files(root,i)[1].exists()]
        if not ready:
            require(args.follow and time.monotonic()-since<1800,"缺少自然墙分片，待采集完成后续跑")
            time.sleep(5)
            continue
        for i in ready:
            d,st=read_piece(root,i,pending.pop(i))
            name=f'{i:06d}'
            records[name]=write(root,folder,name,rare(d),st['hash'],a,seven,args.workers)
            print('future',len(records),name,records[name]['rows'],round(records[name]['seconds'],1),flush=True)
            since=time.monotonic()
    complete(folder,records)


def extra_plan(root):
    require(START+WALLS<EXTRA_START and FUTURE<EXTRA_START,"额外筛查墙号冲突")
    return dict(start=EXTRA_START,n=EXTRA_COUNT,held=3,open=True,part=SCREEN,repeats=N,
              future=FUTURE,rule=sha(root/'rule.json'))


def extra_roots(workers):
    roots=[]
    for i in range(0,EXTRA_COUNT,524288):
        hits=native.rare_roots(EXTRA_START+i,min(524288,EXTRA_COUNT-i),workers,3)
        roots.extend((w,s) for w,s in hits if native.opening_lai(w,s)==3)
    require(roots==sorted(set(roots)) and len(roots)>0,"起手三癞筛选异常")
    return roots


def opened(args,a,seven):
    # 独立筛查起手三癞且首次合格留杠时已开口。本批不参与十万副排名。
    root=args.root
    folder=root/'opened'
    folder.mkdir(exist_ok=True)
    plan=extra_plan(root)
    path=folder/'design.json'
    if path.exists():
        require(read(path)==plan,"独立开口验证方案变化")
    else:
        dump(path,plan)
    roots=extra_roots(args.workers)
    print('opened',len(roots),'candidates',flush=True)
    records={}
    for i in range(0,len(roots),SCREEN):
        rows=roots[i:i+SCREEN]
        name=f'{i:06d}'
        path=folder/(name+'-screen.npz')
        if not path.exists():
            t=time.monotonic()
            screen=gather(a,seven,rows,args.workers,1)
            check(screen,rows,1,a)
            save(path,**screen,seconds=time.monotonic()-t)
        with np.load(path) as z:
            np.testing.assert_array_equal(z['ids'][:,:2],rows)
            screen={k:z[k] for k in COLS}
            seconds=float(z['seconds'])
        select=extra_mask(screen)
        d={k:v[select] for k,v in screen.items()}
        d['out']=d['out'][:,0]
        st=write(root,folder,name,d,sha(path),a,seven,args.workers)
        records[name]=dict(**st,screened=len(rows),screen_seconds=seconds)
        print('opened',i+len(rows),len(roots),st['rows'],round(seconds+st['seconds'],1),flush=True)
    complete(folder,records)


def load_replay(root,key):
    require(key in ('future','opened'),"未知续打集合")
    folder=root/key
    st=read(folder/'done.json')
    rule=sha(root/'rule.json')
    parts=[]
    if key=='future':
        require(set(st['records'])=={f'{i:06d}' for i,n in spans()},"缺少自然场续打")
    else:
        require(read(folder/'design.json')==extra_plan(root),"补筛设计变化")
        roots=extra_roots(4)
        require(set(st['records'])=={f'{i:06d}' for i in range(0,len(roots),SCREEN)},"补筛分片不全")
        st.update(candidates=len(roots),screen_seconds=sum(v['screen_seconds'] for v in st['records'].values()))
    for name,record in sorted(st['records'].items()):
        path=folder/(name+'.npz')
        require(record['rule']==rule and sha(path)==record['hash'],"续打摘要变化")
        if key=='future':
            require(read(files(root,int(name))[1])['hash']==record['origin'],"自然场来源变化")
        else:
            path0=folder/(name+'-screen.npz')
            require(sha(path0)==record['origin'],"开口来源变化")
            with np.load(path0) as z:
                np.testing.assert_array_equal(z['ids'][:,:2],roots[int(name):int(name)+SCREEN])
                expected={k:z[k][extra_mask(z)] for k in COLS}
        with np.load(path) as z:
            if key=='opened':
                for k in COLS:
                    if k=='extra':
                        np.testing.assert_array_equal(expected[k][:,:8],z[k][:,:8])
                        np.testing.assert_allclose(expected[k][:,8],z[k][:,8],atol=1e-4,rtol=1e-5)
                        continue
                    np.testing.assert_array_equal(expected[k],z[k][:,:1] if k=='out' else z[k])
            require(len(z['ids'])==record['rows'] and z['out'].shape==(record['rows'],N,2,2,7),
                    "续打行数不一致")
            parts.append({k:z[k] for k in COLS})
    d={k:np.concatenate([p[k] for p in parts]) for k in COLS}
    ids=d['ids']
    require(len(ids)==st['rows']==len(np.unique(ids[:,:2],axis=0)),"续打座次重复")
    if key=='opened':
        require(extra_mask(d).all() and (opening(ids)==3).all()
                and (ids[:,0]>=EXTRA_START).all() and (ids[:,0]<EXTRA_START+EXTRA_COUNT).all(),
                "独立开口组异常")
    return d,st


if __name__=='__main__':
    p=parser()
    p.add_argument('groups',nargs='+',choices=['opened','natural'])
    p.add_argument('--workers',type=int,default=3)
    p.add_argument('--follow',action='store_true')
    args=p.parse_args()
    a,seven=setup(args)
    for group in args.groups:
        (natural if group=='natural' else opened)(args,a,seven)
