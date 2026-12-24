"""M8 分片审计。out 的最后三轴为 [杠补/留癞，M7关/开，结果]。"""
import numpy as np
import torch

from bridge import INPUT, STATE, ACTION, MAX_ACTIONS
from lai_collect import CHUNK, FIELDS, SPLITS, plan, sha
from small_data import read, require


def validate(d,start,n,test,model,*,root_pairs=None):
    ids,x,e,y,l2 = [d[k] for k in ('ids','obs','extra','out','l2')]
    shape = (n,4 if test else 1)
    require(ids.shape==(*shape,7) and x.shape==(*shape,INPUT) and e.shape==(*shape,9)
            and y.shape==(*shape,2,2,len(FIELDS)), "M8 分片形状错误")
    if root_pairs is None:
        walls = np.arange(start,start+n)[:,None]
        seats = np.arange(4)[None,:] if test else ((walls-1)//4)%4
    else:
        require(not test and np.shape(root_pairs)==(n,2),"指定起点必须为每墙一座")
        walls,seats = np.asarray(root_pairs)[:,0:1],np.asarray(root_pairs)[:,1:2]
    require((ids[:,:,0]==walls).all() and (ids[:,:,1]==seats).all(),"牌墙/座次错位")
    case = ids[:,:,2]>=0
    prior = ids[:,:,6]==1
    require((ids[~case,2:]==-1).all() and not x[~case].any() and not e[~case].any()
            and (y[~case,0]==y[~case,1]).all(), "无机会却发生干预")
    require((ids[case,2]<1024).all() and np.isin(ids[case,5:],[0,1]).all()
            and (ids[case,3:5]>=0).all() and (ids[case,3:5]<MAX_ACTIONS).all(),
            "分支动作或版本错误")
    require(np.isfinite(e).all() and (e[case,0]>13).all() and (e[case,1]>0).all()
            and (e[case,2:8]>=0).all() and (e[case,3]<=e[case,2]).all()
            and (e[case,6]<=e[case,5]).all(), "静态和张或动作差异常")
    if case.any():
        xx = x[case]
        idx = np.arange(len(xx))
        k,g = ids[case,3],ids[case,4]
        act = xx[:,STATE:].reshape(-1,MAX_ACTIONS,ACTION)
        gang = act[idx,g]
        count = (xx[:,:34]*(xx[:,102:136]>0)).sum(1)
        require((count>=2).all() and not act[:,:,8].any() and (act[idx,k,0]==4).all()
                and (gang[:,2]==4).all() and (gang[:,17]==4).all()
                and (gang[:,44]==e[case,5]).all()
                and (xx[:,712]==e[case,0]//4).all(), "多癞、合法动作或杠补和张不一致")
        with torch.inference_mode():
            logits = model(torch.from_numpy(xx))[0].numpy()
        require((np.where(act[:,:,0]>0,logits,-np.inf).argmax(1)==k).all()
                and (logits.argmax(1)==np.where(ids[case,5],k,g)).all(), "A 原选或舍牌不匹配")
        np.testing.assert_allclose(logits[idx,k]-logits[idx,g],e[case,8],atol=1e-4,rtol=1e-5)
    require((y[:,:,:,0,-1]==-1).all(),"关闭 M7 仍过和")
    rev = y[:,:,:,1,-1]
    require((y[:,:,:,0][rev<0]==y[:,:,:,1][rev<0]).all(), "M7 未触发时结果不同")
    require((y[prior,0,0]==y[prior,1,0]).all() and (rev[prior,0]==rev[prior,1]).all()
            and (rev[prior,0]>=0).all() and (rev[prior,0]<ids[prior,2]).all(),
            "M7 先行时的立即和分支或过和记录错误")
    later = case & ~prior
    require(((rev[later]<0)|(rev[later]>ids[later,2,None])).all(),"先后顺序错误")
    if test:
        require(l2.shape==(*shape,len(FIELDS)) and (l2[:,:,0].sum(1)==0).all()
                and (l2[:,:,1].sum(1)<=1).all() and (l2[:,:,-1]==-1).all(),"L2 结算错误")
    else:
        require(not l2.size,"非测试集混入 L2 基准")
    for v in (y,l2) if test else (y,):
        require(np.isin(v[...,1:6],[0,1]).all() and (v[...,2:5]<=v[...,1:2]).all()
                and (v[...,1]+v[...,5]<=1).all(), "和牌、金顶或点炮计数错误")
    return int(case.sum())


def dataset(root,name,parent,seven,model):
    if name=='test':
        lock = read(root/'freeze.json')
        require(lock['gate']==sha(root/'gate.pt') and lock['design']==sha(root/'design.json'),
                "M8 测试必须在冻结后执行")
    require(read(root/'design.json')==plan(parent,seven),"模型或方案变化")
    start,count = SPLITS[name]
    folder = root/name
    stats = read(folder/'done.json')
    cases,seconds,parts = 0,0.,[]
    for i in range(0,count,CHUNK):
        path = folder/f'{i:05d}.npz'
        require(sha(path)==stats['hashes'][path.name],"分片哈希变化")
        with np.load(path,allow_pickle=False) as z:
            d = {k:z[k] for k in ('ids','obs','extra','out','l2')}
            seconds += float(z['seconds'])
        cases += validate(d,start+i,min(CHUNK,count-i),name=='test',model)
        parts.append(d)
    require(cases==stats['cases'] and stats['walls']==count
            and abs(seconds-stats['seconds'])<.00001,"分片计数错误")
    return {k:np.concatenate([d[k] for d in parts]) for k in parts[0]},stats


def opportunities(d):
    # 若 M7 在前，关闭 M7 后该桌在小和处已终局，绝不能把后续分支当成零收益样本训练。
    return (d['ids'][:,:,2]>=0) & (d['ids'][:,:,6]==0)


def pair_delta(d, m7=False):
    y = d['out']
    return (y[:,:,1,int(m7),0]-y[:,:,0,int(m7),0])/6.
