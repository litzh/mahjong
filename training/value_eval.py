"""M9 封存评测。自然墙按四座、三癞专项按一座重抽。"""
import time
import numpy as np

from bridge import dump
from lai_collect import FIELDS
from lai_data import opportunities,pair_delta
from lai_eval import choose,estimate
from lai_fit import load_lai
from small_data import read,require
from small_eval import intervals,REPS
from value_data import archive,lai_count
from value_fit import conservative,inputs,load_model,predict
from value_walls import frozen,natural,parser,setup


def as_cases(d):
    # 三癞专项每墙只有一座，只有原墙的两条结果，不在该组评测 M7。
    selected=d['out'][:,0]
    return dict(obs=d['obs'][:,None],ids=d['ids'][:,None],extra=d['extra'][:,None],
                out=np.repeat(selected[:,None,:,None,:],2,axis=3))


def evaluate(d,obj,eight,special=False,reps=REPS):
    mask=d['ids'][:,:,2]>=0
    reach=opportunities(d)
    info=inputs(d,mask)
    def spread(values):
        expanded=np.zeros_like(mask,dtype=float)
        expanded[mask]=values
        return expanded
    estimates={'m8':estimate(d,eight)}
    lower=np.zeros_like(mask,dtype=float)
    for k in ('once','multi','plus'):
        delta,bound=predict(obj['models'][k],info)
        estimates[k]=spread(delta)
        if k=='plus':
            lower=spread(bound)
    a=d['ids'][:,:,5]==1
    actions={'a':a,**{k:z>0 for k,z in estimates.items()}}
    actions['m9']=mask & conservative(a,lower,obj['margin'])
    changed=reach & (actions['m9']!=a)
    together=mask & (actions['m9']!=a)
    require(not (together & (actions['plus']==a)).any(),"保守门控只能收回改打")
    outcomes={k:choose(d,keep,False) for k,keep in actions.items()}
    if not special:
        outcomes.update(m7=choose(d,a,True),joint=choose(d,actions['m9'],True),l2=d['l2'])
        require((outcomes['joint'][~together]==outcomes['m7'][~together]).all(),
                "没有联合改打时结算变化")
    require((outcomes['m9'][~changed]==outcomes['a'][~changed]).all(),
            "没有单独改打时结算变化")
    scores={k:y[:,:,0]/6. for k,y in outcomes.items()}
    metrics={}
    counts={}
    def add(name,x,m=None):
        require(name not in metrics,"重复比较项目")
        if m is None:
            m=np.ones_like(mask)
        counts[name]=int(m.sum())
        metrics[name]=((x*m).sum(1),m.sum(1))
    totals={}
    for k,y in outcomes.items():
        t=dict(net=float(scores[k].mean()),**{name:float(y[:,:,j].mean())
               for j,name in enumerate(FIELDS[1:6],1)})
        if k in actions:
            t.update(keep=int(actions[k][reach].sum()),changed=int((actions[k][reach]!=a[reach]).sum()))
        totals[k]=t
    for left,right in [('m8','a'),('once','a'),('multi','a'),('plus','a'),('m9','a'),
                       ('m9','m8'),('multi','once'),('plus','multi'),('m9','plus')]:
        add(left+'_'+right,scores[left]-scores[right])
    many=(lai_count(d['obs'].reshape(-1,d['obs'].shape[-1])).reshape(mask.shape)>=3)&reach
    gain=scores['m9']-scores['a']
    label=pair_delta(d)
    for k,m in dict(eligible=reach,many=many,two=reach&~many,changed=changed,
                    to_keep=changed&~a,to_gang=changed&a,veto=reach&~changed&(actions['plus']!=a),
                    retain_a_keep=reach&a&~changed).items():
        add('gain_'+k,gain if k!='veto' else scores['m9']-scores['plus'],m)
        add('hold_'+k,label,m)
    for j,key in enumerate(FIELDS[1:6],1):
        add('m9_'+key,(outcomes['m9'][:,:,j]-outcomes['a'][:,:,j])*100.)
    errors={k:(p-label)**2 for k,p in estimates.items()}
    forecast={}
    for k,p in estimates.items():
        forecast[k]=dict(rmse=float(np.sqrt(errors[k][reach].mean())),
                         mae=float(np.abs(p-label)[reach].mean()),predicted=float(p[reach].mean()))
    forecast['zero']=dict(rmse=float(np.sqrt((label[reach]**2).mean())))
    for u,v in [('multi','once'),('plus','multi'),('plus','m8')]:
        add('mse_'+u+'_'+v,errors[u]-errors[v],reach)
    subgroups={}
    for key,m in [('two',reach&~many),('many',many),('live',reach&(d['extra'][:,:,5]>0)),
                  ('dry',reach&(d['extra'][:,:,5]==0)),('all',reach)]:
        if not m.any():
            continue
        subgroups[key]=dict(count=int(m.sum()),**{k:dict(keep=int(keep[m].sum()),
                    changed=int((keep[m]!=a[m]).sum()),gain=float((scores[k]-scores['a'])[m].mean()))
                    for k,keep in actions.items()})
    if not special:
        for left,right in [('m7','a'),('m9','m7'),('joint','m7'),('joint','a'),('joint','m9'),
                           ('joint','m8'),('a','l2'),('m7','l2'),('m8','l2'),('m9','l2'),('joint','l2')]:
            add(left+'_'+right,scores[left]-scores[right])
        interaction=scores['joint']-scores['m7']-gain
        add('interaction',interaction)
        counts.update(joint_changed=int(together.sum()),joint_eligible=int(mask.sum()),
                      interaction_seats=int((abs(interaction)>1e-8).sum()))
        touched=(outcomes['joint'][:,:,-1]>=0)|(outcomes['m7'][:,:,-1]>=0)
        counts['overlap']=int((touched & together).sum())
        require((abs(interaction[~(together & touched)])<1e-9).all(),"无联合干预却发生交互")
    ci=intervals(metrics,reps)
    diff=gain[changed]
    report=dict(walls=len(mask),seats=mask.size,counts=counts,totals=totals,
                ci=ci,forecast=forecast,groups=subgroups,reps=reps,
                net_sum=float(diff.sum()),up=int((diff>0).sum()),down=int((diff<0).sum()),
                avg_label=float(label[reach].mean()))
    detail=dict(ids=d['ids'],predictions=np.stack(list(estimates.values()),axis=-1),
                names=list(estimates),lower=lower,m9_hold=actions['m9'],**outcomes)
    return report,detail


def run(root,parent,seven,eight):
    start=time.monotonic()
    a,_=setup(root,parent,seven,eight)
    lock=frozen(root)
    obj,_=load_model(root)
    old=load_lai(eight,parent,seven)
    require(all(read(root/k/'done.json')['hashes']==lock[k]['hashes']
                for k in ['base','dev','rare']),"训练档案变化")
    d,stats=natural(root,'test',a)
    r,detail=evaluate(d,obj,old)
    extra,extra_stats=archive(root,'rare_test',parent,seven,eight,a)
    s,rare_detail=evaluate(as_cases(extra),obj,old,True)
    np.savez_compressed(root/'predictions.npz',**detail)
    np.savez_compressed(root/'rare_predictions.npz',**rare_detail)
    dump(root/'summary.json',dict(gate=lock['gate'],test=stats,rare_test=extra_stats,
                                   natural=r,special=s,seconds=time.monotonic()-start))
    for v in [r,s]:
        print(v['seats'],v['groups']['all'])
        print({k:round(t['net'],4) for k,t in v['totals'].items()})
        print('rmse',{k:round(x['rmse'],4) for k,x in v['forecast'].items()})
        for k in ['m9_a','m9_m7','m9_m8','m9_l2','joint_m7','interaction',
                  'm9_plus','multi_once','plus_multi','gain_changed']:
            if k in v['ci']:
                print(k,v['ci'][k])


if __name__=='__main__':
    args=parser().parse_args()
    run(args.root,args.parent,args.seven,args.eight)
