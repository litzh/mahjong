"""M10 冻结评测。M7 开关走各自的真实终局，同一墙下的所有未来和座位一起重抽。"""
import time

import numpy as np

from bridge import dump
from lai_collect import FIELDS
from lai_eval import estimate as eight_estimate
from lai_fit import load_lai
from ppo import sha
from small_data import read,require
from small_eval import REPS,intervals
from three_data import archive,variability
from three_fit import LABELS,actions,decide,estimate,load_three
from three_walls import DEV,GROUPS,frozen,natural,opening,parser,save,setup
from value_data import lai_count
from value_fit import conservative,inputs,load_model,predict

SETS=('three','four','natural')


def dataset(root,key,a):
    # 一律整理为 [墙, 座, 未来, 杠/留, M7 关/开, 结算字段]。
    if key=='natural':
        d,st=natural(root,a)
        d['out']=d['out'][:,:,None]
    else:
        d,st=archive(root,key,a)
        st['noise']=variability(d)
        d={k:v[:,None] for k,v in d.items()}
    d['initial']=opening(d['ids'])
    return d,st


def policies(d,obj,old,nine):
    ids=d['ids']
    mask=ids[:,:,2]>=0
    held=lai_count(d['obs'].reshape(-1,d['obs'].shape[-1])).reshape(mask.shape)
    initial=d['initial']
    three=(initial==3)&(held==3)&mask
    four=(initial==4)&(held==4)&mask
    a=ids[:,:,5]==1
    info=inputs(d,mask)
    def spread(v,m=mask):
        result=np.zeros(mask.shape,dtype=v.dtype)
        result[m]=v
        return result
    m8=eight_estimate(d,old)>0
    _,lower=predict(nine['models']['plus'],info)
    m9=spread(conservative(info[-1],lower,nine['margin']))
    # 三癞头不估四癞、两癞，也不把起手不足三癞的后期机会算入策略。
    estimates={}
    for r in LABELS:
        estimates[r]=spread(estimate(obj['model'],inputs(d,three),r),three) if three.any() else np.zeros(mask.shape)
    value=estimates[16]
    m10=actions(a,held,initial,value,obj['margin'])
    require(not (m10[four]).any() and (m10[~(four|three)]==a[~(four|three)]).all(),
            "M10 干预范围异常")
    choices=dict(a=a,m7=a,m8=m8,m9=m9,m7m8=m8,m7m9=m9,
                 only_four=a&~four,only_three=np.where(three,m10,a),
                 m10=m10,off=m10)
    for r,z in estimates.items():
        choices[f'raw{r}']=np.where(three,decide(a,z,0),a)
    choices.update(gang=a&~(three|four),keep=a|three|four)
    enabled={k:k not in ('a','m8','m9','off') for k in choices}
    return choices,enabled,estimates,dict(eligible=mask,three=three,four=four,
                later_three=(held==3)&(initial<3),from_four=(held==3)&(initial==4),
                later_four=(held==4)&~four,two=held==2)


def select(y,hold,seven):
    return np.where(hold[:,:,None,None],y[:,:,:,1,int(seven)],y[:,:,:,0,int(seven)])


def evaluate(d,obj,old,nine,scope,reps=REPS):
    y=d['out']
    ids=d['ids']
    choices,enabled,est,groups=policies(d,obj,old,nine)
    is_natural=scope=='natural'
    if not is_natural:
        require(groups[scope].all() and y.shape[1]==1,"专项组混入其他状态")
    ref=choices['a']
    change=choices['m10']!=ref
    outcomes={k:select(y,v,enabled[k]) for k,v in choices.items()}
    if is_natural:
        outcomes['l2']=d['l2'][:,:,None]
    require((outcomes['m10'][~change]==outcomes['m7'][~change]).all(),"未改打时偏离 M7")
    prior=ids[:,:,6]==1
    require((outcomes['off'][prior]==outcomes['a'][prior]).all(),"M7 未开启时沿用了过和后的局面")
    net={k:v[:,:,:,0]/6. for k,v in outcomes.items()}
    first={k:v[:,:,0] for k,v in net.items()}
    avg={k:v.mean(2) for k,v in net.items()}
    whole=np.ones_like(ref)
    metrics={}
    counts={}
    def add(k,value,m=whole):
        require(k not in metrics and value.shape==m.shape==ref.shape,"比较形状异常")
        metrics[k]=((value*m).sum(1),m.sum(1))
        counts[k]=int(m.sum())

    def compare(scores,prefix):
        for k in ['a','m7','m8','m9','m7m8','m7m9','only_three','only_four','gang','keep']:
            add(prefix+'m10_'+k,scores['m10']-scores[k])
        for k in ['m7','m8','m9','off']:
            add(prefix+k+'_a',scores[k]-scores['a'])
        for k in ['m7m8','m7m9','only_four','only_three','raw1','raw4','raw16','gang','keep']:
            add(prefix+k+'_m7',scores[k]-scores['m7'])
        add(prefix+'gang_keep',scores['gang']-scores['keep'])
        add(prefix+'m10_raw16',scores['m10']-scores['raw16'])
        add(prefix+'raw16_raw1',scores['raw16']-scores['raw1'])
        interaction=(scores['m10']-scores['m7'])-(scores['off']-scores['a'])
        add(prefix+'interaction',interaction)
        if is_natural:
            for k in ['a','m7','m8','m9','m10']:
                add(prefix+k+'_l2',scores[k]-scores['l2'])
    compare(avg,'')
    if not is_natural:
        compare(first,'original_')

    dif=avg['m10']-avg['m7']
    raw_change=choices['raw16']!=ref
    masks=dict(changed=change,to_keep=change&~ref,to_gang=change&ref,
               raw_to_keep=raw_change&~ref,raw_to_gang=raw_change&ref)
    for k,m in groups.items():
        add('gain_'+k,dif,m)
    for k,m in masks.items():
        add('gain_'+k,avg['raw16']-avg['m7'] if k.startswith('raw_') else dif,m)
    for i,field in enumerate(FIELDS[1:6],1):
        pp=(outcomes['m10'][...,i]-outcomes['m7'][...,i]).mean(2)*100.
        add('pp_'+field,pp)
    for flag,s in [('a_keep',ref),('a_gang',~ref)]:
        add('gang_keep_'+flag,avg['gang']-avg['keep'],s&(groups['three']|groups['four']))
    # 先按本家可见牌效分组，再比较真实两分支。只作专项描述，绝不用于选门槛。
    if scope=='three':
        x,_,names,_,_=inputs(d,groups['three'])
        def feature(name):
            return x[:,names.index(name)].reshape(ref.shape)
        for label,flag in [('shanten',feature('sh_gap')<0),('bonus',feature('lai_bonus')>0),
                           ('opened',feature('opened')>0),('dealer',feature('own_dealer')>0),
                           ('predict',est[16]>0)]:
            for suffix,m in [('yes',flag),('no',~flag)]:
                add('hold_'+label+'_'+suffix,avg['keep']-avg['gang'],m)
    if not is_natural:
        off_diff=(y[:,:,:,0,0,0]-y[:,:,:,1,0,0]).mean(2)/6.
        add('gang_keep_without_m7',off_diff,~prior)
        add('gang_keep_interaction',avg['gang']-avg['keep']-off_diff,~prior)
    touched=(outcomes['m7'][...,-1]>=0)|(outcomes['m10'][...,-1]>=0)
    interaction=net['m10']-net['m7']-net['off']+net['a']
    require((np.abs(interaction[~(change[:,:,None]&touched)])<1e-8).all(),"无联合干预却产生交互")
    require(np.allclose(dif,avg['only_three']+avg['only_four']-2*avg['m7']),
            "三癞和四癞互斥增益不一致")
    stats={}
    for k,v in outcomes.items():
        x=dict(net=float(net[k].mean()),original=float(first[k].mean()),
               **{f:float(v[...,j].mean()) for j,f in enumerate(FIELDS[1:6],1)})
        if k in choices:
            valid=groups['eligible'] & (~prior | enabled[k])
            x.update(changed=int(((choices[k]!=ref)&valid).sum()),keep=int((choices[k]&valid).sum()))
        stats[k]=x
    rmse={}
    if scope=='three':
        target=avg['keep']-avg['gang']
        err={k:(v-target)**2 for k,v in est.items()}
        for k,x in err.items():
            rmse[str(k)]=float(np.sqrt(x.mean()))
        rmse['zero']=float(np.sqrt((target**2).mean()))
        add('mse16_1',err[16]-err[1])
        add('mse16_4',err[16]-err[4])
    counts.update(prior=int(prior.sum()),overlap=int((change&touched.any(2)).sum()),
                  affected=int((np.abs(interaction)>1e-8).any(2).sum()),
                  up=int((dif>0).sum()),down=int((dif<0).sum()))
    result=dict(walls=len(ids),seats=ref.size,futures=y.shape[2],counts=counts,totals=stats,
                ci=intervals(metrics,reps),rmse=rmse,reps=reps,net_sum=float(dif.sum()))
    detail=dict(ids=ids,initial=d['initial'],move=choices['m10'],base=ref,delta=est[16],
                **{k:v[:,:,0] for k,v in outcomes.items()})
    return result,detail


def run(args):
    a,_=setup(args)
    root=args.root
    lock=frozen(root)
    obj,_=load_three(root)
    old=load_lai(args.eight,args.parent,args.seven)
    nine,_=load_model(args.nine)
    for k in ('train',*DEV):
        st=lock['train'] if k=='train' else lock['dev'][k]
        require(st['hashes']==read(root/k/'done.json')['hashes'],"训练或选型数据变化")
    for key in args.keys:
        t=time.monotonic()
        d,stats=dataset(root,key,a)
        report,detail=evaluate(d,obj,old,nine,key)
        path=root/(key+'-predictions.npz')
        save(path,**detail)
        dump(root/(key+'-summary.json'),dict(gate=lock['gate'],stats=stats,report=report,
                predictions=sha(path),seconds=time.monotonic()-t))
        print(key,report['seats'],report['counts']['gain_changed'])
        print({k:round(v['net'],4) for k,v in report['totals'].items()})
        for k in ['m10_m7','m10_m8','m10_m9','m10_l2','only_four_m7','only_three_m7',
                  'raw16_m7','gang_keep','interaction','original_m10_m7']:
            if k in report['ci']:
                print(k,report['ci'][k])


if __name__=='__main__':
    p=parser()
    p.add_argument('keys',nargs='+',choices=SETS)
    run(p.parse_args())
