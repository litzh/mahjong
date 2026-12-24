"""M15 合并不同代实际首改。索引只按来源、动作与桌型生成，训练只读已封存的样本。"""
import time

import numpy as np
import torch

from bridge import dump
from general_fit import target
from ppo import sha
from reliable_collect import dataset as data13
from reliable_eval import wait
from reliable_fit import Gate, calibrate, inputs, train
from replay_collect import (ARMS, BUDGET, CAL, FIELDS, MIX, PARENTS, RANDOM, REPS, SEEDS, SPEC,
                            codes, dataset, parser, public, setup)
from small_data import read, require
from style_collect import dataset as data14
from style_fit import behavior, load as load14
from value_walls import save


def config(seed):
    return dict(SPEC,seeds=[seed*100+i for i in range(1,SPEC['members']+1)],cal_seed=seed*100+30)


def balanced(ids,mask,budget,seed,stream,skip=0):
    require(budget%8==0,'桌型预算必须按八等分配')
    result = []
    for t,units in enumerate(MIX):
        ix = np.flatnonzero(mask&(ids[:,10]==t))
        rng = np.random.default_rng([RANDOM,seed,stream,t])
        n = units*budget//8
        require((skip+1)*n<=len(ix),f'桌型 {t} 数量不足：需要 {(skip+1)*n}，可用 {len(ix)}')
        result.append(rng.permutation(ix)[skip*n:(skip+1)*n])
    return np.concatenate(result)


def choose(new,early,later,seed,budget=BUDGET):
    """组间同一槽位保留相同的对手配置。M12 按三轮无放回分配。"""
    now = balanced(new,new[:,9]>0,budget,seed,1)
    a = balanced(early,early[:,9]==0,budget//8,0,2,SEEDS.index(seed))
    b = balanced(later,np.isin(later[:,9],[1,2,3]),budget//8,seed,3)
    e = balanced(new,new[:,9]==0,budget//4,seed,4)
    return now,a,b,e


def menus(budget,seed):
    latest = np.arange(budget)
    history = np.arange(budget,budget+budget//4)
    explore = np.arange(budget+budget//4,budget+budget//2)
    second,third = latest.copy(),latest.copy()
    for i,m in enumerate(MIX):
        lo,n = sum(MIX[:i])*budget//8,m*budget//8
        slot = slice(lo+3*n//4,lo+n)
        start = lo//8
        h = np.concatenate([history[start:start+n//8],history[budget//8+start:budget//8+start+n//8]])
        third[slot] = second[slot] = h
        third[lo+n//2:lo+3*n//4] = explore[lo//4:(lo+n)//4]
    # 同一行槽位跨组同桌型，共同起点也处于同一训练批次。
    order = np.random.default_rng([RANDOM,seed,5]).permutation(budget)
    return np.stack([v[order] for v in [latest,second,third]])


def slice_rows(d,ix):
    return {k:d[k][ix] for k in FIELDS}


def build(new,early,later,seed,budget=BUDGET):
    selected = choose(new['ids'],early['ids'],later['ids'],seed,budget)
    chunks = [slice_rows(d,ix) for d,ix in zip([new,early,later,new],selected,strict=True)]
    pool = {k:np.concatenate([d[k] for d in chunks]) for k in FIELDS}
    pool['source'] = np.repeat(np.arange(4),[len(v) for v in selected])
    pool['menus'] = menus(budget,seed)
    return pool


def validate(pool,cal,budget=BUDGET):
    ids,source,m = pool['ids'],pool['source'],pool['menus']
    require(len(ids)==3*budget//2 and (ids[:,7]==REPS).all()
            and len(np.unique(ids[:,[0,1,2]],axis=0))==len(ids),'重复起点或重放数量异常')
    require(not np.intersect1d(ids[:,0],cal['ids'][:,0]).size,'训练与校准交叠')
    require((ids[source==0,9]>0).all() and (ids[source==1,9]==0).all()
            and np.isin(ids[source==2,9],[1,2,3]).all() and (ids[source==3,9]==0).all(),
            '采样代次错误')
    fractions = np.array([[8,0,0,0],[6,1,1,0],[4,1,1,2]])
    for j,ix in enumerate(m):
        require(len(ix)==budget and len(np.unique(ix))==budget,'组内重复或超预算')
        np.testing.assert_array_equal(ids[ix,10],ids[m[0],10])
        for t,ratio in enumerate(MIX):
            subset = ix[ids[ix,10]==t]
            np.testing.assert_array_equal(np.bincount(source[subset],minlength=4),
                                          fractions[j]*ratio*budget//64)
    for i,j,n in [(0,1,6),(0,2,4),(1,2,6)]:
        require(len(np.intersect1d(m[i],m[j]))==n*budget//8,'组间配对异常')


def stats(pool):
    ids = pool['ids']
    moves = codes(pool['obs'],ids)
    def describe(ix):
        return dict(n=len(ix),pairs=len(ix)*REPS,walls=len(np.unique(ids[ix,0])),
                    sources=np.bincount(pool['source'][ix],minlength=4).tolist(),
                    tables=np.bincount(ids[ix,10],minlength=4).tolist(),
                    kinds=np.bincount(ids[ix,3],minlength=4).tolist(),
                    no_draw=int((moves[ix]==21).sum()),to_discard=int((moves[ix]==20).sum()),
                    small=int(ids[ix,8].sum()),moves=np.bincount(moves[ix],minlength=100).tolist())
    return {arm:describe(ix) for arm,ix in zip(ARMS,pool['menus'],strict=True)}


def features(data,prob):
    # 旧样本可能参与过 M13 和 M14 训练。只拼入独立历史识别器概率，不读取两代动作预测。
    z,scale,off,kind,move = data
    require(prob.shape==(len(z),4) and np.isfinite(prob).all() and
            np.allclose(prob.sum(1),1,atol=1e-5),'风格后验异常')
    extra = torch.tensor(np.column_stack([prob,np.eye(4)[kind]*prob[:,1:2]]),dtype=torch.float32)
    return torch.cat([z,extra],dim=1),scale,off,kind,move


def samples(d,reader):
    return features(inputs(d),reader.predict(behavior(public(d['obs']))))


def weights_on_union(union):
    ordered = np.unique(union)
    def weights(walls,seed):
        indices = np.searchsorted(ordered,walls)
        np.testing.assert_array_equal(ordered[indices],walls)
        values = np.random.default_rng(seed).exponential(size=len(ordered))[indices]
        return values/values.mean()
    return weights


def fit(pool,cal,reader,seed):
    spec = config(seed)
    left = samples(pool,reader)
    right = samples(cal,reader)
    y = target(pool)
    labels = target(cal)
    walls = pool['ids'][:,0]
    weights = weights_on_union(walls)
    outputs,meta = {},{}
    for arm,ix in zip(ARMS,pool['menus'],strict=True):
        t = time.monotonic()
        params = train(tuple(v[ix] for v in left),y[ix],walls[ix],spec,weights)
        elapsed = time.monotonic()-t
        t = time.monotonic()
        outputs[arm] = calibrate(params,right,labels,cal['ids'][:,0],spec)
        meta[arm] = dict(seconds=elapsed,cal_seconds=time.monotonic()-t,features=left[0].shape[1],
                         steps=spec['members']*spec['epochs']*int(np.ceil(len(ix)/spec['batch'])))
    return outputs,meta

def hashes(root,seed):
    return {k:sha(root/f'{seed}/{k}/done.json') for k in ['train','cal']}


def load(root):
    lock = read(root/'freeze.json')
    require(lock['design']==setup(root) and lock['spec']==SPEC,'冻结记录异常')
    parent = load14(root.parent/'m14-01')
    result = []
    for j,seed in enumerate(SEEDS):
        st = lock[str(seed)]
        folder = root/str(seed)
        require(st['config']==config(seed) and st['sources_sha']==hashes(root,seed)
                and st['parent']==PARENTS[j] and st['pool']==sha(folder/'experience.npz'),
                '训练依据变化')
        gates = []
        for arm in ARMS:
            path = folder/(arm+'.pt')
            require(sha(path)==st['models'][arm],'模型已改变')
            saved = torch.load(path,map_location='cpu',weights_only=True)
            require(saved['seed']==seed and saved['arm']==arm and saved['design']==lock['design'],
                    '模型元数据错误')
            gates.append(Gate(saved['params']))
        result.append((parent[j][0],gates))
    return result


def prepare(root,j,early):
    seed = SEEDS[j]
    later = data14(root.parent/'m14-01',f'{PARENTS[j]}/train')
    fresh = dataset(root,f'{seed}/train')
    pool = build(fresh,early,later,seed)
    d = dataset(root,f'{seed}/cal')
    cal = slice_rows(d,balanced(d['ids'],d['ids'][:,9]>0,CAL,seed,6))
    validate(pool,cal)
    return pool,cal


def run(root,follow):
    torch.set_num_threads(1)
    require(not (root/'freeze.json').exists(),'禁止在评测后覆盖冻结模型')
    lock = dict(design=setup(root),spec=SPEC)
    parent = load14(root.parent/'m14-01')
    early = data13(root.parent/'m13-01','pool','train')
    walls = set()
    for j,seed in enumerate(SEEDS):
        for split in ('train','cal'):
            wait(root,f'{seed}/{split}',follow)
        t = time.monotonic()
        folder = root/str(seed)
        pool,cal = prepare(root,j,early)
        current = set(pool['ids'][:,0])|set(cal['ids'][:,0])
        require(walls.isdisjoint(current),'训练轮次之间有重复墙')
        walls.update(current)
        path = folder/'experience.npz'
        save(path,**pool,cal_ids=cal['ids'])
        meta = dict(parent=PARENTS[j],config=config(seed),sources_sha=hashes(root,seed),
                    pool=sha(path),stats=stats(pool),cal=len(cal['ids']),prepare=time.monotonic()-t)
        outputs,metadata = fit(pool,cal,parent[j][0],seed)
        models = {}
        for arm,p in outputs.items():
            path = folder/(arm+'.pt')
            torch.save(dict(design=lock['design'],arm=arm,seed=seed,params=p),path.with_suffix('.part'))
            path.with_suffix('.part').replace(path)
            models[arm] = sha(path)
        record = dict(**meta,fit=metadata,models=models)
        lock[str(seed)] = record
        dump(folder/'fit.json',record)
        print(seed,[(a,v['n'],v['no_draw'],v['to_discard'],v['small']) for a,v in meta['stats'].items()],
              round(time.monotonic()-t,2),flush=True)
    dump(root/'freeze.json',lock)
    load(root)


if __name__=='__main__':
    p = parser()
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    run(args.root,args.follow)
