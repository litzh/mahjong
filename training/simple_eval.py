"""M11 主评测只用原墙。先聚合同一面墙的所有座次，再对墙重抽。"""
import time
import numpy as np

from ppo import sha
from bridge import dump
from lai_collect import FIELDS as SCORE
from simple_walls import (DRAWS,MARGIN,SEED,START,WALLS,files,parser,read_piece,save,setup,spans)
from small_data import read,require
from three_fit import actions,estimate,inputs,load_three
from three_walls import opening
from value_data import lai_count

POLICIES=('a','m7','m10','m11','l2')
EFFECTS=(('m11','m10'),('m11','m7'),('m11','a'),('m11','l2'),
         ('m10','m7'),('m7','a'),('m10','a'),('a','l2'),('m7','l2'),('m10','l2'))


def ci_metrics(metrics,draws=DRAWS,seed=SEED,*,extra_zeros=0,ratio_diffs=None):
    """每列对为每面墙的分子和分母。压缩完全相同的整行，保留墙的重数。"""
    matrix=np.column_stack([v for pair in metrics.values() for v in pair]).astype(float)
    n=len(matrix)+extra_zeros
    require(len(matrix)>0 and extra_zeros>=0 and np.isfinite(matrix).all()
            and (matrix[:,1::2]>=0).all(),"墙统计异常")
    distinct,multiplicity=np.unique(matrix,axis=0,return_counts=True)
    if extra_zeros:
        distinct=np.vstack((distinct,np.zeros((1,matrix.shape[1]))))
        multiplicity=np.append(multiplicity,extra_zeros)
    def ratio(x):
        a,b=x[...,::2],x[...,1::2]
        return np.divide(a,b,out=np.full_like(a,np.nan),where=b>0)
    means=ratio(matrix.sum(0))
    rng=np.random.default_rng(seed)
    results=[]
    # 从原始 n 面墙均匀有放回抽 n 次，等价于按联合行频数抽多项分布。
    for i in range(0,draws,128):
        w=rng.multinomial(n,multiplicity/n,size=min(draws-i,128))
        results.append(ratio(w@distinct))
    samples=np.concatenate(results)
    stats={}
    def record(key,mean,v,used):
        if not np.isfinite(mean):
            stats[key]=None
            return
        valid=v[np.isfinite(v)]
        if not len(valid):
            stats[key]=None
            return
        lo,one,hi=np.quantile(valid,[.025,.05,.975])
        stats[key]=dict(mean=float(mean),ci95=[float(lo),float(hi)],lower95=float(one),
                        valid=int(len(valid)),walls=int(used.sum()))
    cols={k:j for j,k in enumerate(metrics)}
    for key,j in cols.items():
        record(key,means[j],samples[:,j],matrix[:,2*j+1]>0)
    # 两个策略的实际触发分母可不同。每次重抽分别重算比值，再做配对差。
    for key,(a,b) in (ratio_diffs or {}).items():
        require(key not in stats,'重复的比值差名称')
        i,j=cols[a],cols[b]
        record(key,means[i]-means[j],samples[:,i]-samples[:,j],
               (matrix[:,2*i+1]>0)|(matrix[:,2*j+1]>0))
    return stats


def decisions(d,obj):
    ids=d['ids']
    a=ids[...,5]==1
    initial=opening(ids)
    x=d['obs']
    held=lai_count(x.reshape(-1,x.shape[-1])).reshape(a.shape)
    three=(held==3)&(initial==3)
    four=(held==4)&(initial==4)
    v=np.zeros(a.shape)
    if three.any():
        v[three]=estimate(obj['model'],inputs(d,three))
    ten=actions(a,held,initial,v,obj['margin'])
    simple=a&~(three|four)
    require(not ((ten!=simple)&~(three&ten)).any(),"非起手三癞出现策略分歧")
    return dict(initial=initial,held=held,opened=x[...,681]>0,base=a,ten=ten,simple=simple)


def label_groups(z):
    initial,held,opened=z['initial'],z['held'],z['opened']
    start3=(initial==3)&(held==3)
    later3=(initial<3)&(held==3)
    start4=(initial==4)&(held==4)
    groups=dict(start3=start3,start3_open=start3&opened,start3_closed=start3&~opened,
                later3=later3,later3_open=later3&opened,later3_closed=later3&~opened,
                from4=(initial==4)&(held==3),start4=start4,later4=(initial<4)&(held==4),
                disagree=z['simple']!=z['ten'])
    require(np.array_equal(start3|later3|groups['from4'],held==3)
            and not (groups['disagree']&~start3).any(),"三癞分组错误")
    return groups


def part(d,obj):
    z=decisions(d,obj)
    ids=d['ids']
    y=d['out']
    def select(hold,on=True):
        return np.where(hold[...,None],y[...,1,int(on),:],y[...,0,int(on),:])
    z.update(ids=ids,a=select(z['base'],False),m7=select(z['base']),m10=select(z['ten']),
             m11=select(z['simple']),l2=d['l2'],gang=y[...,0,1,:],keep=y[...,1,1,:])
    diff=z['simple']!=z['ten']
    require((z['m11'][~diff]==z['m10'][~diff]).all() and (z['m10'][diff]==z['keep'][diff]).all()
            and (z['m11'][diff]==z['gang'][diff]).all(),"两策略差异取值错误")
    require((z['m11'][z['base']==z['simple']]==z['m7'][z['base']==z['simple']]).all(),
            "未改首步却改变了 M7 结算")
    return z


def decision(primary):
    return {str(m):bool(primary['lower95'] > -m) for m in (0.,.005,MARGIN)}


def summarize(z,draws=DRAWS):
    walls,seats=z['base'].shape
    require(seats==4,"需要四座配对")
    totals={}
    metrics={}
    groups=label_groups(z)
    net={k:z[k][...,0]/6. for k in (*POLICIES,'gang','keep')}
    full=np.ones_like(z['base'])
    def add(key,y,mask=full):
        require(y.shape==mask.shape and key not in metrics,"统计维度异常")
        metrics[key]=((y*mask).sum(1),mask.sum(1))
    for k in POLICIES:
        totals[k]=dict(net=float(net[k].mean()),total=float(net[k].sum()),
            **{name:float(z[k][...,i].mean()) for i,name in enumerate(SCORE[1:6],1)})
    for l,r in EFFECTS:
        add(l+'_'+r,net[l]-net[r])
    for j,k in enumerate(SCORE[1:6],1):
        add('pp_'+k,(z['m11'][...,j]-z['m10'][...,j])*100.)
    m=z['simple']!=z['base']
    diff=groups['disagree']
    gap=net['m11']-net['m10']
    swing=net['m11']-net['m7']
    require(not (gap[~diff]).any() and not (swing[~m]).any(),"改打范围异常")
    add('m11_changed',swing,m)
    add('on_disagreements',gap,diff)
    add('m11_start3',swing*groups['start3'])
    add('m11_start4',swing*groups['start4'])
    # 只在开口三癞例外时退回 M7，或改为保留三癞，其他座次保持 M11。
    add('except_open_m7',-swing*groups['start3_open'])
    add('except_open_keep',(net['keep']-net['m11'])*groups['start3_open'])
    add('extend_later_gang',(net['gang']-net['m11'])*groups['later3'])
    add('extend_later_keep',(net['keep']-net['m11'])*groups['later3'])
    ci=ci_metrics(metrics,draws)
    counts=dict(changed=int(m.sum()),m10_changed=int((z['ten']!=z['base']).sum()),
                disagree_walls=int(diff.any(1).sum()),nonzero=int((gap!=0).sum()),
                up=int((gap>0).sum()),down=int((gap<0).sum()),two=int((z['held']==2).sum()),
                **{k:int(v.sum()) for k,v in groups.items()})
    blocks=[]
    for i in range(0,walls,10000):
        ix=slice(i,i+10000)
        blocks.append(dict(walls=len(diff[ix]),n=int(diff[ix].sum()),m10=float(gap[ix].mean()),
                           m7=float(swing[ix].mean()),total=float(gap[ix].sum())))
    return dict(walls=walls,seats=walls*4,totals=totals,ci=ci,counts=counts,draws=draws,
                rule=decision(ci['m11_m10']),margin=MARGIN,blocks=blocks)


def run(args):
    t=time.monotonic()
    root=args.root
    a,_=setup(args)
    obj,_=load_three(args.ten)
    done=read(root/'done.json')
    require(done['rule']==sha(root/'rule.json') and done['walls']==WALLS and
            len(done['records'])==len(spans()),"十万副记录不完整")
    all_parts=[]
    for i,n in spans():
        d,st=read_piece(root,i,n,a)
        require(st==done['records'][files(root,i)[1].name],"分片记录变化")
        all_parts.append(part(d,obj))
    z={k:np.concatenate([p[k] for p in all_parts]) for k in all_parts[0]}
    ids=z['ids']
    require(ids.shape==(WALLS,4,7) and (ids[:,:,0]==np.arange(START,START+WALLS)[:,None]).all()
            and (ids[:,:,1]==np.arange(4)).all(),"十万副或座次不连续")
    r=summarize(z)
    path=root/'predictions.npz'
    save(path,**z)
    dump(root/'summary.json',dict(summary=r,predictions=sha(path),rule=done['rule'],
                                  source=sha(root/'done.json'),seconds=time.monotonic()-t))
    print(r['counts'],r['rule'])
    for l,v in EFFECTS:
        print(l,v,r['ci'][l+'_'+v])


if __name__=='__main__':
    run(parser().parse_args())
