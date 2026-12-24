"""M16 校准来源、首改、重抽分母、严重高估及独立路径回归。"""
import unittest

import numpy as np
import torch

from bridge import native
from general_fit import network
from general_play import roles
from reliable_fit import Gate
from simple_eval import ci_metrics
from test_general import Fixed
from test_reliable import FixedGate, Prior
from test_style import Head, Reader
from trust_collect import (ARMS, BOARDS, BOT, CAL, NEW, PROBE, SPEC, SPLITS, STUDIES,
                           labels, select)
from trust_eval import directions, large_loss, probe, summarize
from trust_fit import capacity, menus, refit, validate
from trust_play import CHOOSERS, POLICIES, WIDTH, block, validate as check, variants
from trust_shift import conditional, on_old, transitions
from trust_verify import single


def sample_data():
    n = 2048
    ids = np.zeros((n,12),int)
    ids[:,0] = SPLITS['162'][0]+np.arange(n)
    ids[:,7] = 4
    ids[:,9] = np.tile([1,2,8,16,15,0,24,0],n//8)
    ids[:,10] = np.repeat(np.arange(4),n//4)
    return dict(ids=ids,prev=(ids[:,9]&7)!=0)


def gate(width):
    return Gate(dict(states=[network(width).state_dict() for _ in range(3)],
                     mean=torch.zeros(width),sd=torch.ones(width),
                     coef=torch.randn(112,dtype=torch.float64),
                     boots=torch.randn(112,4,dtype=torch.float64)))


class TrustTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        torch.set_num_threads(1)

    def test_isolation(self):
        spans = sorted(SPLITS.values())
        self.assertTrue(all(s+n<=v for (s,n),(v,_) in zip(spans,spans[1:])))
        self.assertLessEqual(WIDTH*(len(CHOOSERS)+4),2048)
        self.assertEqual([len(labels(s)) for s in CAL],[4,5,4])
        d = sample_data()
        ids = d['ids']
        ii,m = select(ids,np.arange(len(ids))%11,'162',1)
        self.assertEqual(m.sum(),64)
        self.assertEqual((ids[ii,9]==0).sum(),32)
        self.assertEqual(len(ii),len(np.unique(ii)))
        self.assertTrue(set(np.flatnonzero(ids[:,9]&24)).issubset(ii))
        self.assertTrue(np.all((ids[ii[m],9]&7)>0))
        ix,_ = select(ids,np.zeros(len(ids)),'probe',1)
        np.testing.assert_array_equal(ix,np.arange(len(ids)))

    def test_matched(self):
        d = sample_data()
        menu = {}
        for s in STUDIES:
            self.assertGreaterEqual(capacity(d,s),256)
            a,b,c = menu[s] = menus(d,s,256)
            self.assertEqual(len(np.intersect1d(b,c)),192)
            self.assertEqual((d['ids'][c,9]==0).sum(),64)
            self.assertTrue((d['ids'][b,9]&(16 if s=='stress' else 8)).all())
            with self.assertRaises(ValueError):
                validate(d,s,256,np.stack([a,b,b]))
        np.testing.assert_array_equal(menu['162'][0],menu['stress'][0])
        self.assertFalse(np.array_equal(menu['162'][1],menu['stress'][1]))

    def test_frozen_raw(self):
        torch.manual_seed(17)
        d = sample_data()
        n = len(d['ids'])
        data = (torch.randn(n,7),torch.ones(n),torch.zeros(n),np.arange(n)%4,np.arange(n)%100)
        old = gate(7)
        before = old.predict(data)
        fitted,times = refit(old,data,np.sin(np.arange(n)),d['ids'][:,0],'162',menus(d,'162',256))
        for a,b in zip(before,old.predict(data),strict=True):
            np.testing.assert_array_equal(a,b)
        self.assertEqual(set(times),set(ARMS))
        other = [Gate({**old.p,**fitted[k]}) for k in ARMS]
        for g,(p,u) in zip([old,*other],variants(data,old,other),strict=True):
            raw,ref,spread = g.predict(data)
            np.testing.assert_array_equal(raw,before[0])
            np.testing.assert_allclose(p,ref,atol=1e-10)
            np.testing.assert_allclose(u,spread,atol=1e-10)
        self.assertFalse(torch.equal(fitted['prior']['coef'],fitted['current']['coef']))

    def test_ratio_and_overestimate(self):
        a,b = np.array([2,10,0]),np.array([2,1,0])
        stats = ci_metrics({'a':(a,b),'b':(a+5,b+1)},400,19,ratio_diffs={'diff':('a','b')})
        self.assertAlmostEqual(stats['diff']['mean'],4-27/6)
        self.assertLess(stats['diff']['valid'],400)
        np.testing.assert_array_equal(large_loss(np.array([20.,20.,110.]),np.array([-80.,-79.,0.])),
                                      [True,False,False])
        shape = (SPEC['min_walls'],4,1)
        p = np.full(shape,35.)
        zero = np.zeros(shape)
        active = p>0
        self.assertTrue(directions(p,zero,zero,active,zero.astype(int))['0']['severe'])
        active[0] = False
        self.assertFalse(directions(p,zero,zero,active,zero.astype(int))['0']['severe'])

    def test_probe_parent_mapping(self):
        n = len(PROBE)
        ids = np.zeros((n,12),int)
        ids[:,7] = 4
        ids[:,0] = np.arange(n)
        ids[:,9] = 1<<np.arange(n)
        p = np.zeros((n,n,2))
        p[:,:,0] = np.arange(n)[:,None]+1
        z = probe(dict(ids=ids,pred=p,screen=np.zeros((n+10,1)),out=np.zeros((n,4,2,6))),250)
        self.assertEqual(z['stats']['wide']['same']['bias'],2.)
        self.assertEqual(z['stats']['widestress']['same']['bias'],4.)
        self.assertEqual(z['stats']['widestress']['own']['bias'],16.)
        self.assertEqual(z['ci']['wide_vs_m15_mse']['mean'],0.)

    def test_abstention(self):
        n = len(PROBE)
        ids = np.zeros((n,12),int)
        ids[:,7] = 4
        ids[:,9] = 1<<np.arange(n)
        p = np.zeros((n,n,2))
        p[:,:,0] = 2
        p[:,:,1] = 1
        p[0,4,0] = 0
        p[1,7,0] = 1
        t = on_old(dict(ids=ids,pred=p,out=np.zeros((n,4,2,6))))
        self.assertEqual(t['main']['all']['prior']['negative']['n'],1)
        self.assertEqual(t['main']['all']['prior']['protected']['n'],1)
        self.assertEqual(t['main']['all']['prior']['accept']['n'],1)
        self.assertEqual(t['stress']['all']['prior']['accept']['n'],1)

    def test_play(self):
        torch.manual_seed(96)
        parent = [(Reader(),Head(),Head()) for _ in CAL]
        learned = [(Reader(),[gate(145) for _ in ARMS]) for _ in CAL]
        fitted = {}
        for j,s in enumerate(STUDIES):
            src = learned[1 if s=='stress' else j][1][0 if s=='stress' else 2]
            for a in ARMS:
                fitted[a+s] = Gate({**src.p,'coef':torch.randn(112,dtype=torch.float64)})
        prev = [FixedGate(False),FixedGate(True)]
        tools = [Fixed(),Fixed(True),Fixed(True)],Prior(),(prev,((parent,learned),fitted)),lambda f:False
        n,start = 6,271020001
        d = block(tools,start,n,BOARDS['test'],2)
        check(d,start,n,'test')
        for name in NEW:
            env = native.Batch(start,n,1,True,roles(n,0,BOARDS['test']),BOT)
            end,c = single(env,tools,np.zeros(n,int),name)
            np.testing.assert_array_equal(end,d['results'][:,0,POLICIES.index(name)])
            np.testing.assert_array_equal(c,d['changes'][:,0,CHOOSERS.index(name)])
        v = summarize(d,300)
        shifts = transitions(d,300)
        risks = conditional(d,300)
        for k in ARMS:
            if risks[k]:
                self.assertAlmostEqual(risks[k]['mean'],v['details'][k]['all']['risk'])
            self.assertAlmostEqual(sum(x['gain'] for x in shifts['groups'][k].values()),
                                   v['ci'][k+'_vs_m15']['mean'])
            self.assertAlmostEqual(v['totals'][k]['net'],np.mean([v['totals'][k+s]['net'] for s in CAL]))
            self.assertEqual(v['ci'][k+'_vs_m15']['walls'],n)
            self.assertAlmostEqual(v['ci'][k+'_vs_m15_event']['mean'],
                         v['details'][k]['events']['rate']-v['details']['m15']['events']['rate'])


if __name__=='__main__':
    unittest.main()
