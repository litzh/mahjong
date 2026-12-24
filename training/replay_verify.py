"""M15 分开核验 M14 各自的首次改动、跨代菜单和 19 种策略的独立终局。"""
import time

import numpy as np
import torch

import replay_play
import style_play
import style_verify
from bridge import dump, native
from ppo import sha
from reliable_eval import wait
from replay_collect import (ARMS, BOT, BUDGET, CAL, SEEDS, SPLITS, WIDTH, arrangement,
                            dataset, parser, public, setup)
from replay_fit import features, validate
from small_data import read, require
from style_fit import behavior


def audit(root,workers,follow):
    tools = style_play.tools_for(root.parent/'m14-01')
    record = dict(design=setup(root))
    seen = set()
    for seed in SEEDS:
        key = f'{seed}/train'
        wait(root,key,follow)
        d = dataset(root,key)
        screen,ids = d['screen'],d['ids']
        start,n = SPLITS[key]
        for j,name in enumerate(replay_play.TEACHERS):
            mask = (ids[:,9]&(1<<j))!=0
            expected = screen[:,-6:].copy()
            expected[ids[mask,0]-start] = d['out'][mask,0,1]
            for offset in [0,n-WIDTH]:
                seats,_,assignment = arrangement(start+offset,WIDTH)
                env = native.Batch(start+offset,WIDTH,workers,True,assignment,BOT)
                y,_,steps = style_verify.single(env,tools,seats,name,with_steps=True)
                np.testing.assert_array_equal(steps,screen[offset:offset+WIDTH,3+j])
                np.testing.assert_array_equal(y,expected[offset:offset+WIDTH])
        first = screen[:,3:6]>0
        roots = int((ids[:,9]>0).sum())
        st = dict(checked=2*WIDTH,trajectories=6*WIDTH,source=sha(root/key/'done.json'),
                  hits=first.sum(0).tolist(),unique=roots,rows=len(ids),
                  merged=int(first.sum())-roots,neither=int((~first.any(1)).sum()),
                  sources=np.bincount(ids[:,9],minlength=8).tolist())
        print(seed,st,flush=True)
        since = time.monotonic()
        path = root/str(seed)/'fit.json'
        while not path.exists():
            require(follow and time.monotonic()-since<3600,'等待封存菜单超时')
            time.sleep(4)
        folder = path.parent
        meta = read(path)
        require(meta['pool']==sha(folder/'experience.npz'),'菜单摘要变化')
        with np.load(folder/'experience.npz',allow_pickle=False) as data:
            cal = data['cal_ids']
            pool = {k:data[k] for k in ['ids','menus','source']}
            validate(pool,dict(ids=cal))
            require(len(cal)==CAL and pool['menus'].shape==(len(ARMS),BUDGET),'训练或校准数量异常')
            walls = set(pool['ids'][:,0])|set(cal[:,0])
            require(seen.isdisjoint(walls),'跨轮墙号重复')
            seen.update(walls)
            for split,records in [('train',pool['ids'][np.isin(pool['source'],[0,3])]),('cal',cal)]:
                start,n = SPLITS[f'{seed}/{split}']
                require(((records[:,0]>=start)&(records[:,0]<start+n)).all(),'新墙范围错误')
            st.update(pool=meta['pool'],walls=len(walls),budget=BUDGET,cal=CAL)
        record[str(seed)] = st
    dump(root/'sampling-check.json',record)


def predict_one(z,x,prev,combined,name):
    parent,learned = combined
    if name in replay_play.TEACHERS:
        return style_verify.predict_one(z,x,prev,parent,name)
    reader,gates = learned[SEEDS.index(int(name[-3:]))]
    gate = gates[ARMS.index(name[:-3])]
    return gate.predict(features(z,reader.predict(behavior(public(x)))))


def single(env,tools,seats,name):
    return style_verify.single(env,tools,seats,name,predict=predict_one)


def differ(y):
    # 同轮各组之间只要有一组结算不同就加入抽查候选。
    scores = y[:,:,[replay_play.POLICIES.index(k) for k in replay_play.NEW]]
    return (np.ptp(scores.reshape(*scores.shape[:2],len(SEEDS),len(ARMS)),axis=3)>0).any(2)


if __name__=='__main__':
    torch.set_num_threads(1)
    p = parser()
    p.add_argument('--sampling',action='store_true')
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    if args.sampling:
        audit(args.root,args.workers,args.follow)
    else:
        style_verify.verify_paths(args.root,args.workers,args.follow,replay_play,single,differ)
