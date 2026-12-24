"""M10 在单路径上从发牌起选择动作，不读取候选动作的未来结算。"""
from concurrent.futures import ThreadPoolExecutor
import time
import numpy as np

from bridge import dump,native
from lai_collect import BOT,WIDTH,BatchPolicy,play,score
from lai_fit import load_lai
from lai_verify import original
from ppo import sha
from small_data import read,require
from three_eval import SETS,dataset,policies,select
from three_fit import load_three
from three_walls import NATURAL,frozen,parser,setup
from value_data import lai_count
from value_fit import load_model


def verify(args,scope):
    t=time.monotonic()
    a,m7=setup(args)
    root=args.root
    obj,m10=load_three(root)
    m8=load_lai(args.eight,args.parent,args.seven)
    nine,m9=load_model(args.nine)
    lock=frozen(root)
    d,stats=dataset(root,scope,a)
    record=read(root/(scope+'-summary.json'))
    path=root/(scope+'-predictions.npz')
    require(record['stats']==stats and record['gate']==lock['gate'] and sha(path)==record['predictions'],
            "评测记录不匹配")
    moves,on,_,groups=policies(d,obj,m8,nine)
    with np.load(path) as z:
        for name in ('ids','initial'):
            np.testing.assert_array_equal(d[name],z[name])
        np.testing.assert_array_equal(moves['m10'],z['move'])
        for name,v in moves.items():
            real=select(d['out'][:,:,:1],v,on[name])[:,:,0]
            np.testing.assert_array_equal(z[name],real)
        expected=z['m10']
        if scope=='natural':
            rows={'a':(None,original),'m7':(m7,original),'m8':(None,m8),'m9':(None,m9),
                  'm7m8':(m7,m8),'m7m9':(m7,m9),'m10':(m7,m10)}
            for k,(seven,policy) in rows.items():
                for seat in range(4):
                    result=play(a,seven,NATURAL[0],np.full(WIDTH,seat),args.workers,policy,
                                use_opening=k=='m10')
                    np.testing.assert_array_equal(result,z[k][:WIDTH,seat])
            l2=native.Batch(NATURAL[0],WIDTH,args.workers,False,[[2]*4 for _ in range(WIDTH)],BOT)
            sample=np.array([[score(r,s) for s in range(4)] for r in l2.lai_results()])
            np.testing.assert_array_equal(z['l2'][:WIDTH],sample)
    ids=d['ids']
    n=lai_count(d['obs'].reshape(-1,d['obs'].shape[-1])).reshape(ids.shape[:2])
    check=n>=3
    change=moves['m10']!=moves['m7']
    require(not (change&~check).any() and int(change.sum())==record['report']['counts']['gain_changed'],
            "改打数或范围不一致")
    model=BatchPolicy(a)
    def run_one(ix):
        i,s=ix
        wall,seat,_,k,g,_,_=ids[i,s]
        hold=m10(d['obs'][i,s],k,g,d['extra'][i,s],int(d['initial'][i,s]))
        require(hold==moves['m10'][i,s],"批量与单桌策略不一致")
        result=play(model,m7,int(wall),np.array([seat]),1,m10,use_opening=True)[0]
        np.testing.assert_array_equal(result,expected[i,s],err_msg=f'墙 {wall} 座 {seat}')
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        list(pool.map(run_one,zip(*np.where(check))))
    report=dict(gate=lock['gate'],predictions=sha(path),prefix_each=WIDTH*4 if scope=='natural' else 0,
                checked=int(check.sum()),changed=int(change.sum()),seconds=time.monotonic()-t)
    dump(root/(scope+'-verification.json'),report)
    print(scope,report)


if __name__=='__main__':
    p=parser()
    p.add_argument('keys',nargs='+',choices=SETS)
    p.add_argument('--workers',type=int,default=6)
    args=p.parse_args()
    for key in args.keys:
        verify(args,key)
