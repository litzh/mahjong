"""M11 探索性例外研究。只在发现组选择一条例外，每组用不同的墙检验一次。"""
import numpy as np

from bridge import dump
from ppo import sha
from simple_eval import ci_metrics,decisions,label_groups
from simple_replay import COLS,N,load_replay
from simple_walls import DRAWS,START,WALLS,parser,read,require,setup,spans
from three_fit import decide,estimate,inputs,load_three

MIN_DISCOVERY=20
MIN_CONFIRM=10


def alternatives(d,z,obj):
    a=z['base']
    info=inputs(d,slice(None))
    x,_,names,_,_=info
    def col(name):
        return x[:,names.index(name)]
    # 这些条件均在补牌和选择前可见。分组外仍执行 M11。
    tests=dict(open=col('opened')>0,better=col('sh_gap')<0,bonus=col('lai_bonus')>0,
               waits=col('keep_wait')>0,live=col('has_wait')>0,late=col('wall')<=60)
    result=dict(m7=a,m10_head=decide(a,estimate(obj['model'],info),obj['margin']),
                gang=np.zeros_like(a),keep=np.ones_like(a))
    for k,mask in tests.items():
        for condition,select in [('yes',mask),('no',~mask)]:
            for move,hold in [('gang',False),('keep',True)]:
                result[f'{k}_{condition}_{move}']=np.where(select,hold,z['simple'])
    return result


def cases(d,mask,obj):
    data={k:v[mask] for k,v in d.items()}
    z=decisions(data,obj)
    require((z['held']==3).all(),"例外研究只允许三癞")
    return data,z,alternatives(data,z,obj)


def stats(data,z,opts,reps=DRAWS):
    walls,index=np.unique(data['ids'][:,0],return_inverse=True)
    y=(data['out'][:,:,1,1,0]-data['out'][:,:,0,1,0])/6.
    require(y.shape==(len(index),N),"例外分支形状异常")
    def total(v):
        return np.bincount(index,weights=v,minlength=len(walls))
    denom=total(np.ones(len(index)))
    metric={}
    rows={}
    for key,hold in opts.items():
        changed=hold!=z['simple']
        if not changed.any():
            rows[key]=dict(changes=0,changed_walls=0,trimmed=0.)
        else:
            move=hold.astype(float)-z['simple']
            gain=move*y.mean(1)
            rows[key]=dict(changes=int(changed.sum()),changed_walls=int((total(changed)>0).sum()),
                           trimmed=float(gain.sum()-max(0.,total(gain).max())))
            metric[key]=(total(gain),denom)
            metric[key+'_original']=(total(move*y[:,0]),denom)
    if metric:
        ci=ci_metrics(metric,reps)
        for k,r in rows.items():
            if r['changes']:
                r.update(mean=ci[k],original=ci[k+'_original'])
    return dict(n=len(index),walls=len(walls),arms=rows)


def choose(record):
    # 发现组只用于提名。选定后仅考核一条规则，以独立复核组判成败。
    valid=[k for k,r in record['arms'].items() if r['changed_walls']>=MIN_DISCOVERY
           and r['trimmed']>0]
    if not valid:
        return None
    return max(valid,key=lambda k:record['arms'][k]['mean']['lower95'])


def discover(data,mask,obj,reps=DRAWS):
    source,z,candidates=cases(data,mask,obj)
    discovery=stats(source,z,candidates,reps)
    return dict(discovery=discovery,selected=choose(discovery))


def nominate(root,obj,extra):
    parts=[]
    for i,n in spans():
        if i>=WALLS//2:
            break
        path=root/'future'/f'{i:06d}.npz'
        meta=read(path.with_suffix('.json'))
        require(meta['rule']==sha(root/'rule.json') and meta['hash']==sha(path),"提名分片变化")
        with np.load(path) as z:
            use=z['ids'][:,0]<START+WALLS//2
            parts.append({k:z[k][use] for k in COLS})
    d={k:np.concatenate([p[k] for p in parts]) for k in COLS}
    result=dict(rule=sha(root/'rule.json'),opened=discover(extra,np.ones(len(extra['ids']),bool),obj),
                later=discover(d,label_groups(decisions(d,obj))['later3'],obj),
                min_discovery=MIN_DISCOVERY,min_confirm=MIN_CONFIRM)
    path=root/'nomination.json'
    if path.exists():
        require(read(path)==result,"例外提名变化")
    else:
        dump(path,result)
    return result


def analyze(data,mask,other,holdout,obj,locked,reps=DRAWS):
    require(not np.intersect1d(data['ids'][mask,0],other['ids'][holdout,0]).size,"发现和确认墙重叠")
    require(discover(data,mask,obj,reps)==locked,"提名和复核不一致")
    key=locked['selected']
    discovery=locked['discovery']
    if key is None:
        return dict(discovery=discovery,selected=None,confirm=None,passed=False)
    target,tz,options=cases(other,holdout,obj)
    confirm=stats(target,tz,{key:options[key]},reps)
    r=confirm['arms'][key]
    # 两个事后问题，各用单侧 97.5% 下界控制确认时的多重比较。
    passed=r['changed_walls']>=MIN_CONFIRM and r['mean']['ci95'][0]>0
    return dict(discovery=discovery,selected=key,confirm=confirm,passed=bool(passed))


def run(args):
    setup(args)
    root=args.root
    obj,_=load_three(args.ten)
    extra,_=load_replay(root,'opened')
    locked=nominate(root,obj,extra)
    if args.nominate:
        for k in ('opened','later'):
            print(k,locked[k]['selected'])
        return
    d,_=load_replay(root,'future')
    groups=label_groups(decisions(d,obj))
    first=d['ids'][:,0]<START+WALLS//2
    opened=analyze(extra,np.ones(len(extra['ids']),bool),d,groups['start3_open'],obj,locked['opened'])
    later=analyze(d,groups['later3']&first,d,groups['later3']&~first,obj,locked['later'])
    dump(root/'exceptions.json',dict(opened=opened,later=later,rule=sha(root/'rule.json'),
         min_discovery=MIN_DISCOVERY,min_confirm=MIN_CONFIRM))
    for result in (opened,later):
        print(result['selected'],result['confirm'],result['passed'])


if __name__=='__main__':
    p=parser()
    p.add_argument('--nominate',action='store_true')
    run(p.parse_args())
