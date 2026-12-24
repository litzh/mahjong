"""M10 的真实分叉、三癞训练、门槛与独立评测回归。"""
import unittest
from unittest.mock import patch

import numpy as np
import torch

from bridge import native
from lai_collect import play
from lai_verify import original
from test_lai import synthetic
from three_collect import repeated
from three_data import check,delta
from three_eval import evaluate
from three_fit import Gate,actions,decide,estimate,fit,inputs,tune
from three_replay import summarize


def toy():
    d=synthetic()
    d['obs'][:2,0,0]=3
    d['initial']=np.zeros((4,4),int)
    d['initial'][:2,0]=3
    d['out']=d['out'][:,:,None]
    return d


def dummy():
    d=toy()
    # 给出固定的正增益用于触发留癞。
    data={k:v[:2,0] for k,v in d.items()}
    data['out']=np.repeat(data['out'],16,axis=1)
    data['out'][:,:,1,1,0]=60
    return data


class TestThree(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        torch.set_num_threads(1)

    def test_decision_domains(self):
        a=np.array([True,True,False,False,True,False,True])
        current=np.array([4,4,3,3,3,2,3])
        opening=np.array([4,3,3,2,4,2,3])
        adv=np.array([10,10,10,10,-10,10,-5.])
        self.assertEqual(actions(a,current,opening,adv,5).tolist(),
                         [False,True,True,False,True,False,True])
        self.assertEqual(actions(a,current,opening,adv,None).tolist(),
                         [False,True,False,False,True,False,True])
        self.assertEqual(decide(a,adv,5).tolist(),[True,True,True,True,False,True,True])

    def test_validation_guardrails(self):
        def trial(n,y,adv=9.):
            return np.zeros(n,bool),np.full(n,adv),np.full(n,y,dtype=float)
        self.assertEqual(tune([trial(24,2)]*3,500)[0],6)
        self.assertIsNone(tune([trial(11,2),trial(25,2),trial(25,2)],500)[0])
        self.assertIsNone(tune([trial(19,2)]*3,500)[0])
        self.assertIsNone(tune([trial(40,-1)]*3,500)[0])
        spike=trial(24,-1)
        spike[2][0]=600
        pick,rows=tune([trial(24,1),spike,spike],500)
        self.assertIsNone(pick)
        self.assertEqual(rows[0]['stable'],1)
        pick,rows=tune([trial(25,1),trial(25,1),trial(25,-2)],500)
        self.assertIsNone(pick)
        self.assertLessEqual(rows[0]['lower'],0.)

    def test_fit_only_m7_and_gate(self):
        d=dummy()
        model=fit(d)
        np.testing.assert_allclose(delta(d),10)
        obj=dict(model=model,margin=0)
        gate=Gate(obj)
        np.testing.assert_allclose(estimate(model,inputs(d,slice(None))),10)
        x=d['obs'][0]
        self.assertTrue(gate(x,1,2,d['extra'][0],3))
        self.assertFalse(gate(x,1,2,d['extra'][0],2))
        d['out'][:,:,:,0,0]+=2500
        d['ids'][:,0]+=1100000
        np.testing.assert_allclose(estimate(fit(d),inputs(d,slice(None))),10)
        x[0]=4
        with self.assertRaises(ValueError):
            fit(d)

    def test_before_after_m7_and_transfer(self):
        d=toy()
        obj=dict(model=fit(dummy()),margin=0)
        def fake_old(d,old):
            return np.zeros(d['ids'].shape[:2])
        def fake_nine(_,info):
            return None,np.full(len(info[-1]),-1)
        with patch('three_eval.eight_estimate',fake_old),patch('three_eval.predict',fake_nine):
            r,_=evaluate(d,obj,None,dict(models={'plus':None},margin=0),'natural',200)
            self.assertAlmostEqual(r['ci']['m10_m7']['mean'],12/16)
            self.assertAlmostEqual(r['ci']['interaction']['mean'],2/16)
            self.assertEqual(r['counts']['overlap'],2)
            d['initial'][1,0]=2
            r,_=evaluate(d,obj,None,dict(models={'plus':None},margin=0),'natural',200)
            self.assertAlmostEqual(r['ci']['m10_m7']['mean'],15/16)
            self.assertEqual(r['counts']['gain_later_three'],1)
        d['mean']=np.zeros((4,4))
        d['mean'][:2,0]=[15,-3]
        r=summarize(d,obj,200)
        self.assertEqual(r['changed'],1)
        self.assertEqual(r['counts']['later3']['swaps'],0)
        self.assertEqual(r['counts']['later3']['raw_swaps'],1)
        self.assertEqual(r['ci']['later3_raw']['mean'],-3.)

    def test_special_labels_average_before_resampling(self):
        src=dummy()
        obj=dict(model=fit(src),margin=0)
        d={k:v[:,None] for k,v in src.items()}
        d['initial']=np.full((2,1),3)
        d['out'][0,0,0,1,1,0]=0
        d['out'][0,0,1,1,1,0]=120
        with patch('three_eval.eight_estimate',return_value=np.zeros((2,1))), \
             patch('three_eval.predict',return_value=(None,np.full(2,-1))):
            r,_=evaluate(d,obj,None,dict(models={'plus':None},margin=0),'three',200)
        self.assertEqual(r['seats'],2)
        self.assertEqual(r['futures'],16)
        self.assertAlmostEqual(r['ci']['original_m10_m7']['mean'],5.)
        self.assertAlmostEqual(r['ci']['m10_m7']['mean'],10.)
        self.assertAlmostEqual(r['ci']['gang_keep']['mean'],-10.)
        self.assertAlmostEqual(r['ci']['hold_predict_yes']['mean'],10.)
        self.assertIsNone(r['ci']['hold_shanten_yes'])

    def test_real_pairing_and_repeat_order(self):
        class Fixed:
            aux=True
            def __call__(self,x):
                a=x[:,768:].reshape(-1,24,48).float()
                return 10*a[:,:,8]+3*a[:,:,2]+a[:,:,0],None
        model=Fixed()
        roots=native.rare_roots(140000001,131072,2,4)[:1]
        self.assertTrue(roots)
        w,s=roots[0]
        seven=lambda facts: True
        a=repeated(model,seven,roots,2,16)
        b=repeated(model,seven,roots,2,32)
        self.assertTrue(check(b,roots,32,model).all())
        np.testing.assert_array_equal(a['out'],b['out'][:,:16])
        single=play(model,seven,w,np.array([s]),1)
        np.testing.assert_array_equal(single['out'][0],b['out'][0,0])
        def use_opening(x,k,g,e,n):
            self.assertEqual(n,4)
            return original(x,k,g,e)
        out=play(model,seven,w,np.array([s]),1,use_opening,use_opening=True)
        np.testing.assert_array_equal(out[0],b['out'][0,0,b['ids'][0,5],1])
        b['out'][0,-1,0,1,-1]=1
        with self.assertRaises(ValueError):
            check(b,roots,32,model)
