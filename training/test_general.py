"""通用动作模型的配对、可见信息边界、共享前缀与整墙统计。"""
import unittest
import numpy as np
import torch

from bridge import native
from general_collect import (BOT, SPLITS, actions, categories, check, sample)
from general_eval import diagnostic, summarize
from general_fit import Estimator, fit, inputs, margin_scores, target
from general_play import BOARDS, POLICIES, block, roles, validate
from general_verify import single


class Fixed:
    def __init__(self, prefer_pass=False):
        self.prefer_pass = prefer_pass

    def __call__(self,x):
        a = x[:,768:].reshape(-1,24,48).float()
        score = (200*a[:,:,8]+80*a[:,:,2]+4*(a[:,:,5]+a[:,:,6])
                 -100*a[:,:,37]+a[:,:,39]+10*self.prefer_pass*a[:,:,9])
        return score.masked_fill(a[:,:,:10].sum(-1)==0,-1e6),None


class Scorer:
    def __init__(self, include_calls):
        self.include_calls = include_calls
        self.p = dict(margin=0,visible=include_calls)

    def choices(self,x,a,b,gap,facts):
        return np.where((facts[:,16]>0)|((categories(actions(x))==1)&self.include_calls),10.,-1.)


class TestGeneral(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        torch.set_num_threads(1)
        cls.nets = [Fixed(),Fixed(True),Fixed(True)]
        cls.start = 190090001
        cls.sample = sample(cls.nets,cls.start,64,2,False)

    def test_roots_and_candidates(self):
        d = self.sample
        check(d,self.start,64)
        ids = d['ids']
        self.assertTrue((ids[:,3]!=3).any())
        self.assertTrue((ids[:,3]==3).any())
        self.assertFalse((ids[:,6]==2).any())
        bad = ids.copy()
        bad[0,5] = bad[0,4]
        with self.assertRaises(ValueError):
            check(dict(d,ids=bad),self.start,64)
        other = sample(self.nets,self.start,64,1,False)
        for key in d:
            np.testing.assert_array_equal(d[key],other[key])

    def test_only_public_facts(self):
        d = self.sample
        ids = d['ids'].copy()
        ids[:,[0,1,2,3,6,7,8]] = -123
        hidden = dict(d,ids=ids,out=d['out']+400,original=d['original']+100)
        for visible in [True,False]:
            for a,b in zip(inputs(d,visible),inputs(hidden,visible),strict=True):
                torch.testing.assert_close(a,b)
        for a,b in zip(inputs(d,False),inputs(dict(d,facts=d['facts']*12),False),strict=True):
            torch.testing.assert_close(a,b)
        _,scale,offset = inputs(d,True)
        self.assertTrue((scale>=300).all() and (offset>=0).all())

    def test_pair_labels_and_data_split(self):
        ids = np.zeros((2,9),int)
        ids[:,7] = [4,8]
        out = np.zeros((2,8,2,6),np.int64)
        out[:,0,1,0] = 48
        out[:,1,0,0] = 12
        out[0,4:,1,0] = 999
        np.testing.assert_array_equal(target(dict(ids=ids,out=out)),[1.5,.75])
        spans = sorted(SPLITS.values())
        self.assertTrue(all(i+n<=j for (i,n),(j,_) in zip(spans,spans[1:])))
        ids[:,0] = 1
        v = margin_scores(ids,np.array([1.,6.]),np.array([3.,-3.]),[0,5],1,2)
        self.assertEqual(v[0]['lower'],0.)
        self.assertEqual(v[1]['changes'],1)

    def test_coverage_and_estimator(self):
        d = self.sample
        estimators = []
        for visible in (True,False):
            xy = inputs(d,visible)
            params = list(fit(xy,target(d),visible,seeds=[7],epochs=[1]))[-1]
            params.update(margin=0)
            est = Estimator(params)
            estimators.append(est)
            self.assertEqual(est.predict(xy).shape,(len(d['ids']),))
        # 使用微型相同墙数的统计计算。诊断脚本总分母为正式预设。
        r = diagnostic(d,*estimators,300)
        self.assertEqual(r['roots'],len(d['ids']))

    def test_joint_evaluation_agrees_with_independent_paths(self):
        tools = self.nets,Scorer(True),Scorer(False),lambda f: f[0]<100
        n = 4
        for key in ('test','mixed'):
            opp = BOARDS[key]
            d = block(tools,self.start,n,opp,2)
            validate(d,self.start,n,key,0,0)
            st = summarize(d,300)
            self.assertEqual(st['seats'],n*4)
            self.assertGreater(st['actual_changed'],0)
            self.assertAlmostEqual(st['ci']['m12_a']['mean'],
                                   st['totals']['m12']['net']-st['totals']['a']['net'])
            for s in [0,2]:
                for j,name in enumerate(POLICIES[:-1]):
                    env = native.Batch(self.start,n,1,True,roles(n,s,opp),BOT)
                    expected = single(tools,env,[(self.start+i,s) for i in range(n)],name)
                    np.testing.assert_array_equal(expected,d['results'][:,s,j],err_msg=name)


if __name__=='__main__':
    unittest.main()
