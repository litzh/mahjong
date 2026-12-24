"""M11 直接实打复核。分片写入后即可运行，输入策略不接触已知结算。"""
from concurrent.futures import ThreadPoolExecutor
import time
import numpy as np

from bridge import dump,native
from lai_collect import BOT,play,score
from lai_verify import original
from ppo import sha
from simple_eval import label_groups,part
from simple_walls import (START,WALLS,WIDTH,files,parser,read,read_piece,require,rule,
                          setup,spans)
from three_fit import load_three


def verify_piece(d,a,seven,obj,ten,workers,pool):
    z=part(d,obj)
    ids=z['ids']
    start=int(ids[0,0,0])
    scenarios=dict(a=(None,original),m7=(seven,original),m10=(seven,ten),m11=(seven,rule))
    prefix=0
    if start==START or start+len(ids)==START+WALLS:
        # 留意末片最后一个不足整批的边界。
        n=WIDTH if start==START else len(ids)%WIDTH or WIDTH
        offset=0 if start==START else len(ids)-n
        for k,(m7,policy) in scenarios.items():
            for s in range(4):
                v=play(a,m7,start+offset,np.full(n,s),workers,policy,use_opening=k in ('m10','m11'))
                np.testing.assert_array_equal(v,z[k][offset:offset+n,s])
        l2=native.Batch(start+offset,n,workers,False,[[2]*4 for _ in range(n)],BOT)
        expected=np.array([[score(r,s) for s in range(4)] for r in l2.lai_results()])
        np.testing.assert_array_equal(expected,z['l2'][offset:offset+n])
        prefix=n*4
    groups=label_groups(z)
    change=z['simple']!=z['base']
    def direct(pair):
        i,s=pair
        wall,seat,_,k,g,_,_=ids[i,s]
        x,e=d['obs'][i,s],d['extra'][i,s]
        initial=native.opening_lai(int(wall),int(seat))
        require(rule(x,k,g,e,initial)==z['simple'][i,s] and ten(x,k,g,e,initial)==z['ten'][i,s],
                "标量和向量留杠决策不一致")
        for name in ('m11','m10','m7'):
            if name=='m10' and not groups['disagree'][i,s]:
                continue
            if name=='m7' and not change[i,s]:
                continue
            m7,policy=scenarios[name]
            actual=play(a,m7,int(wall),np.array([seat]),1,policy,use_opening=name!='m7')[0]
            np.testing.assert_array_equal(actual,z[name][i,s],err_msg=f'墙 {wall} 座位 {s} 策略 {name}')
    critical=z['held']>=3
    list(pool.map(direct,zip(*np.where(critical))))
    return dict(start=start,n=len(ids),prefix_each=prefix,critical=int(critical.sum()),
                disagreements=int(groups['disagree'].sum()),changes=int(change.sum()))


def run(args):
    root=args.root
    a,seven=setup(args)
    obj,ten=load_three(args.ten)
    folder=root/'checks'
    folder.mkdir(exist_ok=True)
    pending=dict(spans())
    records=[]
    since=time.monotonic()
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        while pending:
            ready=[i for i in pending if files(root,i)[1].exists()]
            if not ready:
                require(args.follow and time.monotonic()-since<1800,"分片未完成")
                time.sleep(5)
                continue
            for i in ready:
                path=folder/f'{i:06d}.json'
                n=pending.pop(i)
                d,st=read_piece(root,i,n,a)
                if path.exists():
                    r=read(path)
                    require(r['hash']==st['hash'] and r['rule']==st['rule'] and r['n']==n
                            and r['start']==START+i,"实打复核来源变化")
                else:
                    t=time.monotonic()
                    r=verify_piece(d,a,seven,obj,ten,args.workers,pool)
                    r.update(hash=st['hash'],rule=st['rule'],seconds=time.monotonic()-t)
                    dump(path,r)
                records.append(r)
                since=time.monotonic()
                if len(records)%10==0:
                    print('checked',len(records),sum(p['critical'] for p in records),flush=True)
    totals={k:sum(p[k] for p in records) for k in
            ('prefix_each','critical','disagreements','changes','seconds','n')}
    require(totals['n']==WALLS and len(records)==len(spans()),"实打复核不完整")
    dump(root/'verification.json',dict(totals=totals,records=records,rule=sha(root/'rule.json')))
    print(totals)


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=3)
    p.add_argument('--follow',action='store_true')
    run(p.parse_args())
