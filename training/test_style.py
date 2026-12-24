"""M14 公开信息、首改并集、配对初始化、同墙重复及独立路径回归。"""
import unittest

import numpy as np
import torch

from bridge import INPUT, native
from general_play import roles
from style_collect import (BOARDS, BOT, SEEDS, SPLITS, arrangement, public, select)
from style_eval import auc, summarize
from style_fit import behavior, config, extend
from style_play import CHOOSERS, NEW, POLICIES, block, validate
from style_verify import single
from test_general import Fixed
from test_reliable import FixedGate, Prior


class Reader:
    def predict(self,x):
        return np.tile([.05,.9,.03,.02],(len(x),1))


class Head:
    def predict(self,d):
        allow = d[0][:,-9].numpy()>.5
        value = np.where(d[3]==np.where(allow,1,3),15.,1.)
        return value,value,np.full(len(value),5.)


class StyleTest(unittest.TestCase):
    def test_visible_only(self):
        x = np.zeros((2,INPUT),np.uint8)
        x[:,728:740] = [1,1,2,3,1,3,0,0,2,2,1,7]
        y = x.copy()
        y[:,:306] = 4
        y[:,408:442] = 5
        y[:,544:578] = 6
        y[:,680:728] = 2
        y[:,768:] = 7
        y[:,730:732] = 3
        y[:,734:736] = 4
        np.testing.assert_array_equal(public(x),public(y))
        self.assertTrue(torch.equal(behavior(public(x)),behavior(public(y))))
        y[0,307] = 1
        self.assertFalse(torch.equal(behavior(public(x)),behavior(public(y))))

    def test_union(self):
        ids = np.zeros((520,12),int)
        ids[:,9] = np.repeat([1,2,3,4,5],[75,98,15,110,222])
        use = select(ids,220000001)
        self.assertEqual(len(use),256)
        self.assertEqual(len(set(use)),256)
        self.assertTrue(set(range(188)).issubset(use))
        ids[:320,9] = 2
        self.assertEqual(len(select(ids,220000001)),320)

    def test_separate_seeds(self):
        spans = sorted(SPLITS.values())
        self.assertTrue(all(a+n<=b for (a,n),(b,_) in zip(spans,spans[1:])))
        keys = []
        for seed in SEEDS:
            spec = config(seed)
            keys += [*spec['seeds'],spec['style_seed'],*range(spec['cal_seed'],spec['cal_seed']+spec['boot'])]
            for k in ('train','history','cal'):
                start,n = SPLITS[f'{seed}/{k}']
                seats,t,_ = arrangement(start,n)
                for j,c in enumerate((4,2,1,1)):
                    np.testing.assert_array_equal(np.bincount((4*seats+np.arange(n)%4)[t==j]),
                                                  np.full(16,n*c//128))
        self.assertEqual(len(keys),len(set(keys)))

    def test_reader_channels(self):
        z = torch.rand(5,137)
        data = z,torch.ones(5),torch.zeros(5),np.array([0,1,2,3,0]),np.zeros(5,int)
        old = np.ones((5,2,2))
        base = extend(data,old,None)[0]
        aware = extend(data,old,Reader().predict(z))[0]
        self.assertEqual(base.shape,aware.shape)
        self.assertTrue(torch.equal(base[:,:-10],aware[:,:-10]))
        self.assertFalse(base[:,-10:].any())
        self.assertTrue(aware[:,-10:].any())
        with self.assertRaises(ValueError):
            extend(data,old,np.ones((5,4)))

    def test_tied_rank(self):
        t = np.array([False,True,False,True])
        self.assertEqual(auc(t,np.ones(4)),.5)
        self.assertEqual(auc(t,t),1.)
        self.assertEqual(auc(t,~t),0.)

    def test_seed_average_and_deployment(self):
        torch.set_num_threads(1)
        models = [(Reader(),Head(),Head()) for _ in SEEDS]
        old = [FixedGate(False),FixedGate(True)]
        tools = [Fixed(),Fixed(True),Fixed(True)],Prior(),(old,models),lambda f:f[0]<100
        n,start = 6,237010001
        for key in ('test','mixed'):
            d = block(tools,start,n,BOARDS[key],2)
            validate(d,start,n,key)
            for name in NEW[:2]:
                env = native.Batch(start,n,1,True,roles(n,0,BOARDS[key]),BOT)
                end,c = single(env,tools,np.zeros(n,int),name)
                np.testing.assert_array_equal(end,d['results'][:,0,POLICIES.index(name)])
                np.testing.assert_array_equal(c,d['changes'][:,0,CHOOSERS.index(name)])
            stats = summarize(d,300)
            for b in ('pure','pool','base'):
                c = stats['ci']
                v = c['style_vs_'+b]
                self.assertEqual(v['walls'],n)
                self.assertAlmostEqual(v['mean'],sum(c['style_vs_'+b+'_'+g]['mean'] for g in ('small','rest')))
                self.assertAlmostEqual(v['mean'],stats['totals']['style']['net']-stats['totals'][b]['net'])
                self.assertAlmostEqual(v['mean'],np.mean([
                    c[f'style{s}_vs_'+(f'base{s}' if b=='base' else b)]['mean'] for s in SEEDS]))


if __name__=='__main__':
    unittest.main()
