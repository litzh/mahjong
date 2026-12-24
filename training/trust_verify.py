"""M16 单模型独立重打。核对首次出手、原墙结算、配对校准集及冻结后的实际触发。"""
import numpy as np
import torch

import replay_verify
import style_verify
import trust_play
from bridge import dump, native
from ppo import sha
from reliable_eval import wait
from replay_fit import features
from small_data import read, require
from style_fit import behavior
from trust_collect import (ARMS, BOT, CAL, NEW, SPLITS, STUDIES, arrangement, dataset,
                           labels, parser, public, setup, tools15)
from trust_fit import capacity, family, menus, origin, validate


def predict_one(z,x,prev,combined,name):
    old,fitted = combined
    if name not in NEW:
        return replay_verify.predict_one(z,x,prev,old,name)
    s = STUDIES[NEW.index(name)//len(ARMS)]
    reader,_ = origin(old[1],s)
    return fitted[name].predict(features(z,reader.predict(behavior(public(x)))))


def single(env,tools,seats,name):
    return style_verify.single(env,tools,seats,name,predict=predict_one)


def differ(y):
    z = y[:,:,[trust_play.POLICIES.index(k) for k in NEW]]
    return (np.ptp(z.reshape(*z.shape[:2],len(STUDIES),len(ARMS)),axis=3)>0).any(2)


def trajectories(d,key,tools,workers):
    start,n = SPLITS[key]
    screen,ids = d['screen'],d['ids']
    checked = 0
    width = 128
    for j,name in enumerate(labels(key)):
        hit = (ids[:,9]&(1<<j))!=0
        selected = ids[hit,0]-start
        have = screen[:,3+j]==0
        have[selected] = True
        expected = screen[:,-6:].copy()
        expected[selected] = d['out'][hit,0,1]
        forecasts = np.zeros((n,2))
        forecasts[selected] = d['pred'][hit,j]
        for off in [0,n-width]:
            seats,_,assignment = arrangement(start+off,width)
            env = native.Batch(start+off,width,workers,True,assignment,BOT)
            def log(t,step,a,b,p,u):
                if have[off+t]:
                    np.testing.assert_allclose([p,u],forecasts[off+t],rtol=1e-4,atol=.002)
            func = predict_one if key=='probe' else replay_verify.predict_one
            y,_,steps = style_verify.single(env,tools,seats,name,predict=func,with_steps=True,on_change=log)
            np.testing.assert_array_equal(steps,screen[off:off+width,3+j],err_msg=name)
            keep = have[off:off+width]
            np.testing.assert_array_equal(y[keep],expected[off:off+width][keep])
            checked += int(keep.sum())
    return dict(trajectories=len(labels(key))*2*width,endpoints=checked)


def audit(root,workers,follow):
    tools = tools15(root.parent/'m15-01')
    record = dict(design=setup(root))
    data = {}
    for key in CAL:
        wait(root,key,follow)
        d = data[key] = dataset(root,key)
        st = trajectories(d,key,tools,workers)
        record[key] = dict(**st,source=sha(root/key/'done.json'))
        print(key,st,flush=True)
    import time
    t = time.monotonic()
    while not (root/'freeze.json').exists():
        require(follow and time.monotonic()-t<1800,'未冻结')
        time.sleep(3)
    freeze = read(root/'freeze.json')
    budget = min(capacity(data[CAL[family(s)]],s) for s in STUDIES)
    require(budget==freeze['budget'],'样本预算不一致')
    for s in STUDIES:
        d = data[CAL[family(s)]]
        path = root/s/'indices.npz'
        require(freeze[s]['indices']==sha(path),'样本索引变化')
        with np.load(path,allow_pickle=False) as z:
            validate(d,s,budget,z['indices'])
            np.testing.assert_array_equal(z['indices'],menus(d,s,budget))
            np.testing.assert_array_equal(z['ids'],d['ids'][z['indices']])
    record.update(budget=budget,freeze=sha(root/'freeze.json'))
    dump(root/'sampling-check.json',record)


def verify(root,workers,follow):
    wait(root,'probe',follow)
    t = trust_play.tools_for(root)
    stats = trajectories(dataset(root,'probe'),'probe',t,workers)
    dump(root/'probe-check.json',dict(**stats,source=sha(root/'probe/done.json'),
                                      freeze=sha(root/'freeze.json')))
    print('probe',stats,flush=True)
    style_verify.verify_paths(root,workers,follow,trust_play,single,differ)


if __name__=='__main__':
    torch.set_num_threads(1)
    p = parser()
    p.add_argument('--sampling',action='store_true')
    p.add_argument('--follow',action='store_true')
    args = p.parse_args()
    (audit if args.sampling else verify)(args.root,args.workers,args.follow)
