"""M9 分层、重复标签、保守修正与评测方向回归。"""
from pathlib import Path
import tempfile
import unittest

import numpy as np
import torch

from bridge import INPUT
from value_check import diagnose
from value_collect import continuations
from value_data import checks,paired,weights
from value_eval import as_cases,evaluate
from value_fit import Gate,cluster_weights,conservative,inputs,predict,train,tune
from value_four import compare
from value_recheck import chosen
from value_walls import frozen


def toy():
    n=10
    ids=np.zeros((n,7),np.int64)
    ids[:,0]=[91000001,91000002,91000003,91000004,91000005,*range(101000001,101000006)]
    ids[:,2:5]=[2,1,2]
    ids[2,5]=1
    x=np.zeros((n,INPUT),np.uint8)
    x[:,0]=2
    x[2:,0]=3
    x[:,102]=4
    x[:,34:68]=2
    x[:,712]=12
    act=x[:,768:].reshape(-1,24,48)
    act[:,1,0]=4
    act[:,2,[2,17]]=4
    extra=np.zeros((n,9),np.float32)
    extra[:,[0,1,8]]=[48,300,-2]
    extra[2,8]=1
    out=np.zeros((n,4,2,7),np.int64)
    out[:,:,:,-1]=-1
    out[:,:,1,0]=[60,120,180,240]
    return dict(ids=ids,obs=x,extra=extra,out=out,initial=np.arange(n)>=3)


class ValueTests(unittest.TestCase):
    def test_four_screen_and_action_signs(self):
        from bridge import native
        all_roots=native.rare_roots(106000001,131072,2)
        self.assertEqual(all_roots,native.rare_roots(106000001,131072,3,3))
        four=native.rare_roots(106000001,131072,3,4)
        self.assertTrue(four and set(four)<set(all_roots))
        with self.assertRaises(ValueError):
            native.rare_roots(106000001,2,1,5)
        a=np.array([True,False,True])
        hold=np.array([False,True,True])
        ci=compare(np.array([-9.,3.,6.]),a,a,a,hold,200)
        for k,v in dict(m9_a=4.,gang_a=1.,m9_gang=3.,taken=9.,missed=-6.,other=3.).items():
            self.assertAlmostEqual(ci[k]['mean'],v)

    def test_weights_by_root_not_replica(self):
        d=toy()
        self.assertEqual(checks(d,d['ids'][:,:2],4).sum(),10)
        np.testing.assert_array_equal(paired(d).mean(1),np.full(10,25.))
        w=weights(d)
        np.testing.assert_allclose(w[:3],1)
        np.testing.assert_allclose(w[3:],2/7)
        ww=cluster_weights(w,d['initial'],np.random.default_rng(27))
        self.assertAlmostEqual(ww[:3].sum(),3.)
        self.assertAlmostEqual(ww[3:].sum(),2.)
        d['out'][0,0,0,-1]=11
        with self.assertRaises(ValueError):
            checks(d,d['ids'][:,:2],4)

    def test_policy_tie_and_orientation(self):
        a=np.array([True,False,True,False])
        lower=np.array([5.,5.,10.,11.])
        self.assertEqual(conservative(a,lower,5.).tolist(),[True,False,False,True])
        margin,_=tune(a,lower,np.array([1,-1,-1,1]))
        self.assertEqual(margin,5.)
        d=toy()
        info=inputs(d,slice(None))
        p=train(d,draws=8)
        delta,bound=predict(p,info)
        np.testing.assert_allclose(delta,25.)
        np.testing.assert_allclose(bound,np.where(info[-1],-25.,25.))
        self.assertTrue(Gate(p,10)(d['obs'][0],1,2,d['extra'][0]))
        d['out'][:,:,:,0]*=-1
        d['ids'][:,0]+=100000
        np.testing.assert_array_equal(predict(p,inputs(d,slice(None)))[0],delta)

    def test_controlled_comparison_and_freeze(self):
        d=toy()
        models={k:train(d,one=k=='once',draws=8 if k=='plus' else 0)
                for k in ('once','multi','plus')}
        class Baseline:
            def predict(self,x,scale,names):
                return np.zeros(len(x))
        r,_=evaluate(as_cases(d),dict(models=models,margin=10),Baseline(),True,100)
        self.assertEqual(r['totals']['m9']['changed'],9)
        self.assertAlmostEqual(r['ci']['m9_a']['mean'],9.)
        self.assertAlmostEqual(r['ci']['m9_m8']['mean'],10.)
        self.assertAlmostEqual(r['ci']['mse_multi_once']['mean'],225.)
        diag=diagnose(d,dict(models=models,margin=10),Baseline(),100)
        self.assertAlmostEqual(diag['ci']['mse_multi_once']['mean'],-225.)
        self.assertAlmostEqual(diag['ci']['gain_m9']['mean'],22.5)
        self.assertAlmostEqual(diag['rmse']['multi'],0.)
        rows=chosen(as_cases(d),dict(models=models,margin=10))
        self.assertEqual(rows['out'].shape,(9,2,7))
        np.testing.assert_allclose(rows['bound'],25)
        self.assertEqual(len(chosen(as_cases(d),dict(models=models,margin=30))['ids']),0)
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(FileNotFoundError):
                frozen(Path(tmp))

    def test_first_future_is_original(self):
        class Fixed:
            def __call__(self,x):
                a=x[:,768:].reshape(-1,24,48).float()
                return 10*a[:,:,8]+3*a[:,:,2]+a[:,:,0],None
        from bridge import native
        roots=native.rare_roots(106000001,4096,2)[:3]
        self.assertTrue(roots)
        one=continuations(Fixed(),roots,1,1)
        many=continuations(Fixed(),roots,3,4)
        other=continuations(Fixed(),roots,1,4,108000001)
        self.assertTrue((one['ids'][:,2]>=0).any())
        np.testing.assert_array_equal(one['ids'],many['ids'])
        np.testing.assert_array_equal(one['obs'],many['obs'])
        np.testing.assert_array_equal(one['out'][:,0],many['out'][:,0])
        np.testing.assert_array_equal(one['out'][:,0],other['out'][:,0])
        self.assertFalse(np.array_equal(other['out'][:,1:],many['out'][:,1:]))
