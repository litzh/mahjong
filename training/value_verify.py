"""M9 在真实牌墙上逐步出牌核对。复用 M8 的四策略前缀核对与全部改打座次复跑。"""
from concurrent.futures import ThreadPoolExecutor
import time

import numpy as np

from bridge import dump
from lai_collect import BatchPolicy,WIDTH,play
from lai_eval import four
from lai_fit import load_lai
from lai_verify import verify
from small_data import read,require
from value_data import archive
from value_fit import load_model
from value_walls import WALLS,frozen,natural,parser,setup


def run(root,parent,seven,eight,workers):
    t=time.monotonic()
    a,gate7=setup(root,parent,seven,eight)
    old=load_lai(eight,parent,seven)
    _,gate9=load_model(root)
    lock=frozen(root)
    summary=read(root/'summary.json')
    d,stats=natural(root,'test',a)
    require(summary['gate']==lock['gate'] and stats==summary['test'],"自然墙评测记录变化")
    with np.load(root/'predictions.npz') as z:
        np.testing.assert_array_equal(d['ids'],z['ids'])
        selected=z['m9_hold']
        for name,values in four(d,selected).items():
            key={'m8':'m9','both':'joint'}.get(name,name)
            np.testing.assert_array_equal(z[key],values)
        for seat in range(4):
            direct=play(a,None,WALLS['test'][0],np.full(WIDTH,seat),workers,old)
            np.testing.assert_array_equal(z['m8'][:WIDTH,seat],direct)
    report=verify(a,gate7,gate9,d,selected,workers)
    counts=summary['natural']['counts']
    require(report['changed']==counts['joint_changed'] and report['overlap']==counts['overlap'],
            "自然墙改打计数错误")
    for row in report['scalar_differences']:
        row['policy']={'m8':'m9','both':'joint'}.get(row['policy'],row['policy'])
    extra,st=archive(root,'rare_test',parent,seven,eight,a)
    require(st==summary['rare_test'],"专项评测记录变化")
    with np.load(root/'rare_predictions.npz') as z:
        np.testing.assert_array_equal(extra['ids'],z['ids'][:,0])
        expected=z['m9'][:,0]
    def rare(i):
        wall,s=extra['ids'][i,:2]
        actual=play(BatchPolicy(a),None,int(wall),np.array([s]),1,gate9)[0]
        np.testing.assert_array_equal(actual,expected[i])
    with ThreadPoolExecutor(max_workers=workers) as pool:
        list(pool.map(rare,range(len(expected))))
    report.update(gate=lock['gate'],rare=len(expected),seconds=time.monotonic()-t)
    dump(root/'verification.json',report)
    print({k:v for k,v in report.items() if k!='scalar_differences'})


if __name__=='__main__':
    p=parser()
    p.add_argument('--workers',type=int,default=6)
    args=p.parse_args()
    run(args.root,args.parent,args.seven,args.eight,args.workers)
