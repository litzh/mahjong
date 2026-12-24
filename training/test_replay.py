"""M15 跨代采样、同预算配对、独立推理与统计回归。"""
import unittest

import numpy as np
import torch

from bridge import INPUT, native
from general_collect import actions
from general_play import roles
from replay_audit import breakdown
from replay_collect import (BOARDS, BOT, FIELDS, MIX, SEEDS, SPLITS, arrangement,
                            select, stratified)
from replay_eval import CONTRASTS, GROUPS, probe_stats, summarize
from replay_fit import build, config, features, validate, weights_on_union
from replay_play import CHOOSERS, NEW, POLICIES, TEACHERS, WIDTH, block, predict, validate as verify
from replay_verify import differ, single
from test_general import Fixed
from test_reliable import FixedGate, Prior
from test_style import Head, Reader


def fake(start,mask):
    ids = np.zeros((1024,12),int)
    ids[:,0] = start+np.arange(len(ids))
    ids[:,7] = 4
    ids[:,9] = np.resize(mask,len(ids))
    ids[:,10] = np.repeat(np.arange(4),256)
    d = {k:np.zeros(len(ids)) for k in FIELDS}
    return dict(d,ids=ids,teachers=np.ones(len(ids)),old=np.ones(len(ids)))


def models():
    parent = [(Reader(),Head(),Head()) for _ in SEEDS]
    learned = [(Reader(),[FixedGate(i==0),FixedGate(i!=0),FixedGate(True)]) for i in range(3)]
    return [FixedGate(False),FixedGate(True)],(parent,learned)


class TestReplay(unittest.TestCase):
    def test_sampling(self):
        ids = fake(0,[0,0,0,1,3,7])['ids']
        x = np.zeros((len(ids),INPUT),np.uint8)
        ids[:,5] = 1
        actions(x)[:,0,2] = 1
        actions(x)[:,1,0] = 1
        keep = np.flatnonzero(ids[:,9])
        np.testing.assert_array_equal(select(ids,x,'151/cal',1),keep)
        for key in ('151/train','probe'):
            use = select(ids,x,key,1)
            self.assertEqual(len(use),len(keep)+64)
            self.assertEqual(len(np.unique(use)),len(use))
            self.assertTrue(set(keep).issubset(use))
            np.testing.assert_array_equal(np.bincount(ids[use[ids[use,9]==0],10]),np.array(MIX)*8)
        ix = np.arange(100)
        picks = stratified(ix,np.minimum(ix,5),6,np.random.default_rng(1))
        self.assertTrue(set(range(5)).issubset(picks))

    def test_paired_menus(self):
        fresh = fake(5000,[1,7,0])
        early,later = fake(8000,[0,1]),fake(10000,[0,1,2,3,4])
        cal = fake(12000,[1])
        seen = set()
        for seed in SEEDS:
            pool = build(fresh,early,later,seed,256)
            self.assertEqual(set(pool),set(FIELDS)|{'menus','source'})
            validate(pool,cal,256)
            h = pool['ids'][pool['source']==1,0]
            self.assertTrue(seen.isdisjoint(h))
            seen.update(h)
            with self.assertRaises(ValueError):
                validate(pool,fresh,256)
            pool['ids'][1] = pool['ids'][0]
            with self.assertRaises(ValueError):
                validate(pool,cal,256)
        self.assertEqual(len(seen),96)

    def test_initialization(self):
        spans = sorted(SPLITS.values())
        self.assertTrue(all(s+n<=v for (s,n),(v,_) in zip(spans,spans[1:])))
        keys = []
        for seed in SEEDS:
            spec = config(seed)
            keys.extend([*spec['seeds'],*range(spec['cal_seed'],spec['cal_seed']+spec['boot'])])
            start,n = SPLITS[f'{seed}/train']
            seat,table,_ = arrangement(start,n)
            for j,c in enumerate(MIX):
                np.testing.assert_array_equal(np.bincount((4*seat+np.arange(n)%4)[table==j]),
                                              np.full(16,n*c//128))
        self.assertEqual(len(set(keys)),len(keys))
        w = weights_on_union(np.arange(21))
        a,b = w([0,1,1,2,3],151),w([1,2,15,17],151)
        self.assertEqual(a[1],a[2])
        self.assertAlmostEqual(a[1]/a[3],b[0]/b[1])
        self.assertAlmostEqual(a.mean(),1.)

    def test_inputs(self):
        z = torch.rand(4,137)
        data = z,torch.ones(4),torch.zeros(4),np.arange(4),np.zeros(4)
        out = features(data,Reader().predict(z))[0]
        self.assertTrue(torch.equal(out[:,:137],z))
        self.assertEqual(out.shape[1],145)
        torch.testing.assert_close(out[:,-4:],.9*torch.eye(4))
        with self.assertRaises(ValueError):
            features(data,np.ones((4,4)))
        # 改变所有历史动作估值，M15 的实际预测保持不变。
        x = np.zeros((6,INPUT),np.uint8)
        actions(x)[:,0,9] = actions(x)[:,1,0] = 1
        args = x,np.zeros(6,int),np.ones(6,int),np.ones(6),np.zeros((6,25)),np.zeros(6)
        old,bundle = models()
        class Observe:
            def __init__(self):
                self.calls = []

            def predict(self,data):
                self.calls.append(data[0].clone())
                return FixedGate(False).predict(data)
        observe = Observe()
        bundle[1][0][1][0] = observe
        p,_ = predict((old,bundle),*args)
        q,_ = predict((old[::-1],bundle),*args)
        self.assertFalse(np.array_equal(p[:,1:3],q[:,1:3]))
        self.assertTrue(torch.equal(*observe.calls))
        np.testing.assert_array_equal(p[:,6:],q[:,6:])

    def test_probe(self):
        ids = fake(0,[1])['ids'][:8]
        ids[:,9] = [0,1,2,3,8,16,32,63]
        ids[:,0] //= 2
        raw = np.zeros((8,3,2))
        raw[:,:,0] = [-1,0,1]
        forecasts = {k:raw*(i+1) for i,k in enumerate(GROUPS)}
        d = probe_stats(ids,np.zeros(8),np.zeros(8),forecasts,10,300)
        self.assertEqual([d['groups'][k]['n'] for k in ('first','old_only','both','random')],[4,3,1,1])
        self.assertAlmostEqual(d['groups']['all']['models']['m14']['rmse'],np.sqrt(2/3))
        self.assertEqual(d['ci']['all_memory_vs_latest']['walls'],4)
        self.assertAlmostEqual(d['ci']['all_memory_vs_latest']['mean'],10/3)

    def test_action_direction(self):
        name = 'latest152'
        y = np.zeros((1,4,len(POLICIES),6),int)
        c = np.full((1,4,len(CHOOSERS),4),-1,int)
        p = np.zeros_like(c,float)
        y[0,:,POLICIES.index(name),0] = [-120,60,0,0]
        c[0,:2,CHOOSERS.index(name)] = [[2,0,2,0],[2,2,0,0]]
        p[0,:2,CHOOSERS.index(name),0] = [4,12]
        _,stats = breakdown(dict(results=y,changes=c,pred=p),name)
        self.assertEqual(stats['2'],dict(n=1,rate=.25,actual=-20.,pred=4.,gain=-5.))
        self.assertEqual(stats['20']['gain'],2.5)

    def test_deployment(self):
        torch.set_num_threads(1)
        tools = [Fixed(),Fixed(True),Fixed(True)],Prior(),models(),lambda f:f[0]<100
        n,start = 6,254000001
        self.assertLessEqual(WIDTH*(4+len(CHOOSERS)),2048)
        for key in ('test','mixed'):
            d = block(tools,start,n,BOARDS[key],2)
            verify(d,start,n,key)
            self.assertEqual(differ(d['results'][:,:,:,0]).shape,(n,4))
            for name in [*NEW,*TEACHERS]:
                env = native.Batch(start,n,1,True,roles(n,0,BOARDS[key]),BOT)
                end,c = single(env,tools,np.zeros(n,int),name)
                np.testing.assert_array_equal(end,d['results'][:,0,POLICIES.index(name)])
                np.testing.assert_array_equal(c,d['changes'][:,0,CHOOSERS.index(name)])
            out = summarize(d,300)
            for a,b in CONTRASTS:
                k = a+'_vs_'+b
                ci = out['ci']
                self.assertEqual(ci[k]['walls'],n)
                self.assertAlmostEqual(ci[k]['mean'],out['totals'][a]['net']-out['totals'][b]['net'])
                self.assertAlmostEqual(ci[k]['mean'],np.mean([ci[f'{a}{s}_vs_{b}{s}']['mean'] for s in SEEDS]))
                for u,v in [('small','rest'),('no_draw','outside')]:
                    self.assertAlmostEqual(ci[k]['mean'],ci[k+'_'+u]['mean']+ci[k+'_'+v]['mean'])


if __name__=='__main__':
    unittest.main()
