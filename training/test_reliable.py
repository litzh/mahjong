"""M13 同预算、动作可见性、校准、共享路径与单路径。"""
import unittest
import numpy as np
import torch

from bridge import native
from general_play import BOARDS,roles
from reliable_collect import (BOT, QUOTA, SPLITS, TABLES, WIDTH, layout, select)
from reliable_fit import Gate,calibrate,inputs,network,weights
from reliable_eval import band_id,reliability,summarize
from reliable_play import CHOOSERS,POLICIES,block,validate
from reliable_strata import compare
from reliable_verify import direct
from test_general import Fixed


class Prior:
    def choices(self,x,a,b,gap,facts):
        return np.where(facts[:,16]>0,20.,5.)


class FixedGate:
    def __init__(self,reverse):
        self.reverse = reverse

    def predict(self,data):
        k = data[3]
        raw = np.where(k==1,8.,-1.)
        p = np.where(k==(3 if self.reverse else 1),20.,5.)
        return raw,p,np.full(len(p),7.)


class TestReliable(unittest.TestCase):
    def test_layout(self):
        start,n = SPLITS['train']
        seat,t,_ = layout(start,n,'pure')
        seat2,t2,rows = layout(start,n,'pool')
        np.testing.assert_array_equal(seat,seat2)
        self.assertTrue((t==0).all())
        idx = np.arange(n)
        for g,c in enumerate([4,2,1,1]):
            m = t2==g
            self.assertEqual(m.sum(),n*c//8)
            np.testing.assert_array_equal(np.bincount(4*seat[m]+idx[m]%4),np.full(16,n*c//128))
        for i in range(128):
            self.assertEqual(np.roll(rows[i],-seat[i]).tolist(),[0,*TABLES[t2[i]]])
        np.testing.assert_array_equal(layout(start+WIDTH,WIDTH,'pool')[1],t2[WIDTH:2*WIDTH])
        self.assertFalse(set(np.arange(start,start+n))&set(range(SPLITS['cal'][0],sum(SPLITS['cal']))))

    def test_sampling(self):
        ids = np.zeros((350,12),int)
        ids[92:155,9] = 1
        ids[155:,9] = 2
        ix = select(ids,200000001)
        self.assertEqual(len(ix),QUOTA)
        self.assertEqual(len(np.unique(ix)),QUOTA)
        self.assertEqual((ids[ix,9]==0).sum(),92)
        ids[:,2:5] += 25
        np.testing.assert_array_equal(ix,select(ids,200000001))
        with self.assertRaises(ValueError):
            select(ids[:100],200000001)

    def test_ensemble_and_visible_inputs(self):
        torch.set_num_threads(1)
        rng = np.random.default_rng(24)
        n = 64
        ids = np.zeros((n,12),int)
        ids[:,5] = 1
        x = np.zeros((n,1920),np.uint8)
        x[:,768] = 4
        x[:,816] = 4
        x[:,712] = rng.integers(20,size=n)
        d = dict(ids=ids,obs=x,gap=np.ones(n),facts=np.zeros((n,25)),
                 prior=rng.normal(size=n))
        data = inputs(d)
        ids[:,[0,1,2,3,6,7,8,9,10,11]] = 123
        d.update(out=np.ones((n,4,2,6)),screen=np.ones((n,10)))
        for a,b in zip(data,inputs(d),strict=True):
            np.testing.assert_array_equal(a,b)
        walls = np.arange(n)//2
        w = weights(walls,17)
        np.testing.assert_array_equal(w[::2],w[1::2])
        z = data[0]
        p = dict(mean=z.mean(0),sd=z.std(0,unbiased=False).clamp_min(.001),
                 states=[network(z.shape[1]).state_dict() for _ in range(3)])
        gate = Gate(calibrate(p,data,np.zeros(n),walls))
        _,ev,u = gate.predict(data)
        self.assertTrue((u>=0).all() and np.isfinite(ev).all())
        np.testing.assert_array_equal(gate.take(data),ev>u)

    def test_bands_and_calibration(self):
        pred = np.array([-1.,0.,10.,20.,40.,50.])
        np.testing.assert_array_equal(band_id(pred),[0,0,1,2,3,4])
        r = reliability(pred-5,pred,np.ones(6,bool))
        self.assertEqual(r['ece'],5.)
        self.assertEqual(r['bias'],5.)
        self.assertEqual(r['bins']['nonpos']['n'],2)

    def test_conditional_errors(self):
        y = np.array([-2.,3.,5.])
        p = dict(pure=np.zeros(3),pool=y.copy())
        result = compare(np.array([1,1,2]),y,p,{k:v>0 for k,v in p.items()},300)
        self.assertEqual(result['walls'],2)
        self.assertIsNone(result['ci']['pure_chosen'])
        self.assertEqual(result['ci']['pool_chosen']['mean'],4.)
        self.assertAlmostEqual(result['ci']['pool_vs_pure_mse']['mean'],-38/3)

    def test_independent_deployment(self):
        torch.set_num_threads(1)
        nets = [Fixed(),Fixed(True),Fixed(True)]
        prior = Prior()
        new = [FixedGate(False),FixedGate(True)]
        tools = nets,prior,new,lambda f:f[0]<100
        n = 4
        start = 210090001
        for key in ('test','mixed'):
            d = block(tools,start,n,BOARDS[key],2)
            validate(d,start,n,key)
            stats = summarize(d,300)
            self.assertAlmostEqual(stats['ci']['pool_vs_pure']['mean'],
                                   stats['totals']['pool']['net']-stats['totals']['pure']['net'])
            for k in ('pure','pool'):
                sub = stats['details'][k]
                self.assertEqual(sub['prior_above']['n']+sub['prior_below']['n'],sub['n'])
                self.assertAlmostEqual(sum(stats['ci'][k+'_prior_'+v+'_gain']['mean']
                                           for v in ('above','below')),
                                       stats['ci'][k+'_vs_a']['mean'])
                if sub['n']:
                    self.assertAlmostEqual(stats['ci'][k+'_chosen_mse_vs12']['mean'],
                                           sub['rmse']**2-sub['prior_on_chosen']['rmse']**2)
            for name in CHOOSERS:
                env = native.Batch(start,n,1,True,roles(n,0,BOARDS[key]),BOT)
                actual,_ = direct(env,nets,prior,new,np.zeros(n,int),name)
                np.testing.assert_array_equal(actual,d['results'][:,0,POLICIES.index(name)])


if __name__=='__main__':
    unittest.main()
