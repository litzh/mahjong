"""M8 保留评测。用同一门控和同一面墙计算四格差分，再按整面墙重抽。"""
import time

import numpy as np
import torch

from bridge import dump
from lai_collect import FIELDS, parser
from lai_data import dataset, opportunities, pair_delta
from lai_fit import load_lai, samples
from model import load
from small_data import read, require
from small_eval import intervals, REPS


def choose(d,keep,m7):
    return np.where(keep[:,:,None],d['out'][:,:,1,int(m7)],d['out'][:,:,0,int(m7)])


def four(d,pred):
    a = d['ids'][:,:,5]==1
    hold = pred>0
    return dict(a=choose(d,a,False),m7=choose(d,a,True),
                m8=choose(d,hold,False),both=choose(d,hold,True))


def estimate(d,gate):
    mask = d['ids'][:,:,2]>=0
    result = np.zeros(mask.shape,dtype=np.float64)
    result[mask] = gate.predict(*samples(d,mask))
    return result


def effects(v):
    net = {k:r[:,:,0]/6. for k,r in v.items()}
    result = {k:net[first]-net[second] for k,first,second in [
        ('m8_a','m8','a'),('both_m7','both','m7'),('both_a','both','a'),
        ('both_m8','both','m8'),('m7_a','m7','a'),('m8_m7','m8','m7'),
        ('a_l2','a','l2'),('m7_l2','m7','l2'),('m8_l2','m8','l2'),('both_l2','both','l2'),
        ('gang_a','gang','a'),('keep_a','keep','a'),('m8_vs_always_gang','m8','gang')]}
    result['interaction'] = result['both_m7']-result['m8_a']
    np.testing.assert_allclose(result['interaction'],result['both_m8']-result['m7_a'],atol=1e-9)
    return result


def summarize(d,pred,reps=REPS):
    v = four(d,pred)
    y = d['out']
    idx = d['ids']
    v.update(l2=d['l2'],gang=y[:,:,0,0],keep=y[:,:,1,0])
    effects_by_seat = effects(v)
    eligible = opportunities(d)
    all_cases = idx[:,:,2]>=0
    before = idx[:,:,6]==1
    a_hold,hold = idx[:,:,5]==1,pred>0
    changed = eligible & (hold!=a_hold)
    joint_changed = all_cases & (hold!=a_hold)
    require((v['m8'][~changed]==v['a'][~changed]).all()
            and (v['both'][~joint_changed]==v['m7'][~joint_changed]).all(),
            "未改变首步的座次结果必须一致")
    any_pass = (v['m7'][:,:,-1]>=0)|(v['both'][:,:,-1]>=0)
    interaction = effects_by_seat['interaction']
    require((np.abs(interaction[~(joint_changed & any_pass)])<1e-9).all(),"无联合干预却发生交互")
    metrics = {}
    def add(name,value,mask=None):
        require(name not in metrics,"重复指标名 "+name)
        if mask is None:
            mask = np.ones_like(eligible)
        metrics[name] = ((value*mask).sum(1),mask.sum(1))
    totals = {}
    for key,results in v.items():
        totals[key] = dict(net=float(results[:,:,0].mean()/6),passes=int((results[:,:,-1]>=0).sum()),
                           **{name:float(results[:,:,i].mean()) for i,name in enumerate(FIELDS[1:-1],1)})
    for key,diff in effects_by_seat.items():
        add(key,diff)
    for left,right in [('m8','a'),('both','m7')]:
        for i,name in enumerate(FIELDS[1:-1],1):
            add(f'{left}_{right}_{name}',(v[left][:,:,i]-v[right][:,:,i])*100.)
    add('changed_gain',effects_by_seat['m8_a'],changed)
    add('joint_changed_gain',effects_by_seat['both_m7'],joint_changed)
    add('eligible_gain',effects_by_seat['m8_a'],eligible)
    add('joint_eligible_gain',effects_by_seat['both_m7'],all_cases)
    add('all_m7_delta',pair_delta(d,True),all_cases)
    # 对照每个多癞机会都留与每次都杠时，启用 M7 所改变的两支相对收益。
    add('fixed_interaction',pair_delta(d,True)-pair_delta(d),eligible)
    delta = pair_delta(d)
    obs,extra = d['obs'],d['extra']
    count = (obs[:,:,:34]*(obs[:,:,102:136]>0)).sum(2)
    live = extra[:,:,5]>0
    groups = {}
    def describe(key,subset):
        mask = eligible & subset
        n = int(mask.sum())
        r = dict(count=n,walls=int(mask.any(1).sum()),keep=int(hold[mask].sum()),
                 a_keep=int(a_hold[mask].sum()))
        add(key,delta,mask)
        if n:
            r.update(predicted=float(pred[mask].mean()),mean=float(delta[mask].mean()),
                     wall=float(extra[mask,0].mean()),opened=float(obs[mask,681].mean()),
                     gang_live=float(extra[mask,5].mean()),changed=int(changed[mask].sum()),
                     gain=float(effects_by_seat['m8_a'][mask].mean()))
            for side,name in enumerate(('gang','hold')):
                a = y[mask,side,0]
                r[name] = dict(net=float(a[:,0].mean()/6),
                               **{k:float(a[:,j].mean()) for j,k in enumerate(FIELDS[1:-1],1)})
        groups[key] = r
    for key,mask in dict(eligible=eligible,live=live,dry=~live,two=count==2,many=count>=3,
                         opened=obs[:,:,681]>0,closed=obs[:,:,681]==0,
                         m8_keep=hold,m8_gang=~hold,a_keep=a_hold,a_gang=~a_hold,
                         to_keep=~a_hold&hold,to_gang=a_hold&~hold,
                         early=extra[:,:,0]>60,late=extra[:,:,0]<=60).items():
        describe(key,mask)
    # 不把 M7 触发后的座次筛选为主比较样本。此处仅数发生重叠及贡献的局数。
    counts = dict(eligible=int(eligible.sum()),joint_eligible=int(all_cases.sum()),
                  prior=int(before.sum()),changed=int(changed.sum()),joint_changed=int(joint_changed.sum()),
                  overlap=int((joint_changed & any_pass).sum()),
                  nonzero=int((np.abs(interaction)>1e-9).sum()),
                  positive=int((interaction>1e-9).sum()),negative=int((interaction< -1e-9).sum()),
                  joint_keep=int((hold & all_cases).sum()))
    decomposition = {}
    for l,r in [('m8','a'),('both','m7')]:
        dif = v[l][:,:,0]-v[r][:,:,0]
        z = v[l][:,:,2]-v[r][:,:,2]
        decomposition[l] = {k:dict(count=int(np.count_nonzero(mask)),net=float(dif[mask].sum()/6))
                            for k,mask in [('new_gold',z>0),('lost_gold',z<0),
                                          ('same_gold',(z==0)&(dif!=0))]}
    ci = intervals(metrics,reps)
    return dict(walls=len(idx),hands=int(eligible.size),counts=counts,totals=totals,groups=groups,
                ci=ci,decomposition=decomposition,reps=reps,
                rmse=float(np.sqrt(((pred[eligible]-delta[eligible])**2).mean())))


def run(root,parent,seven):
    torch.set_num_threads(1)
    start = time.monotonic()
    gate = load_lai(root,parent,seven)
    a,_ = load(parent)
    lock = read(root/'freeze.json')
    for name in ('train','dev'):
        require(dataset(root,name,parent,seven,a)[1]==lock[name],"冻结档案变化")
    d,stats = dataset(root,'test',parent,seven,a)
    pred = estimate(d,gate)
    report = summarize(d,pred)
    np.savez_compressed(root/'predictions.npz',ids=d['ids'],delta=pred,**four(d,pred))
    report.update(gate=lock['gate'],test=stats,seconds=time.monotonic()-start)
    dump(root/'summary.json',report)
    print(report['counts'])
    print({k:round(t['net'],4) for k,t in report['totals'].items()})
    for k in ('m8_a','both_m7','both_a','m7_a','both_m8','m8_l2','both_l2','interaction',
              'eligible','live','dry','m8_keep','m8_gang','to_keep','to_gang'):
        print(k,report['ci'][k])


if __name__=='__main__':
    args = parser().parse_args()
    run(args.root,args.parent,args.seven)
