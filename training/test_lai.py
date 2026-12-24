"""M8 同桌分叉、可达性、单路径还原和四格效应。"""
import unittest
from unittest.mock import patch

import numpy as np
import torch

from bridge import INPUT, ROW, native
from lai_collect import BOT, BatchPolicy, opportunities as actions, play, score
from lai_data import opportunities, validate
from lai_eval import summarize
from lai_fit import Gate, fit, samples
from lai_verify import original


def synthetic():
    # 第一面墙 A 先遇留癞，杠 0、留 +10，留后 M7 再加 5。
    # 第二面墙 A 本来已经小和，M7 先过后，杠 0、留 -3。
    ids = np.full((4,4,7),-1,np.int64)
    ids[:,:,0] = np.arange(1,5)[:,None]
    ids[:,:,1] = np.arange(4)
    ids[0,0,2:] = [11,1,2,0,0]
    ids[1,0,2:] = [15,1,2,0,1]
    obs = np.zeros((4,4,INPUT),np.uint8)
    obs[:2,0,0] = 2
    obs[:2,0,102] = 4
    obs[:2,0,34:68] = 2
    obs[:2,0,712] = 12
    act = obs[:,:,768:].reshape(4,4,24,48)
    act[:2,0,1,0] = 4
    act[:2,0,2,[2,17]] = 4
    extra = np.zeros((4,4,9),np.float32)
    extra[:2,0,[0,1,8]] = [48,300,-1]
    out = np.zeros((4,4,2,2,7),np.int64)
    out[:,:,:,:,-1] = -1
    out[0,0,1,:,0] = [60,90]
    out[0,0,1,1,-1] = 21
    out[1,0,:,1,-1] = 7
    out[1,0,1,1,0] = -18
    return dict(ids=ids,obs=obs,extra=extra,out=out,l2=out[:,:,0,0].copy())


class TestLai(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        torch.set_num_threads(1)

    def test_single_table_uses_batch_path(self):
        class Model:
            aux = True
            def __call__(self,x):
                return x+len(x),x[:,0]+len(x)
        batch = BatchPolicy(Model())
        x = torch.tensor([[1.,2.]])
        logits,values = batch(x)
        torch.testing.assert_close(logits,x+2)
        torch.testing.assert_close(values,x[:,0]+2)
        torch.testing.assert_close(batch(x.repeat(3,1))[0],x.repeat(3,1)+3)

    def test_weights_and_order(self):
        d = synthetic()
        pred = np.zeros((4,4))
        pred[:2,0] = 100
        r = summarize(d,pred,reps=300)
        self.assertEqual(r['counts']['overlap'],2)
        self.assertEqual(r['counts']['eligible'],1)
        self.assertEqual(r['counts']['joint_eligible'],2)
        for key,expected in dict(m8_a=10/16,both_m7=12/16,interaction=2/16,
                                 fixed_interaction=5,all_m7_delta=6,eligible=10,
                                 m8_vs_always_gang=10/16).items():
            self.assertAlmostEqual(r['ci'][key]['mean'],expected)
        self.assertIsNone(r['ci']['m8_gang'])

    def test_labels_excluded_and_checks(self):
        d = synthetic()
        def net(x):
            out = torch.zeros(len(x),24)
            out[:,2] = 1
            return out,None
        self.assertEqual(validate(d,1,4,True,net),2)
        mask = opportunities(d)
        x,scale,cols = samples(d,mask)
        self.assertEqual(x.shape,(1,48))
        d['out'][1,0,0,1,-1] = 19
        with self.assertRaises(ValueError):
            validate(d,1,4,True,net)
        d['out'] *= -1
        d['ids'][:,:,0] += 80000000
        torch.testing.assert_close(samples(d,mask)[0],x)
        with patch('lai_fit.EPOCHS',(1,)),patch('lai_fit.SEEDS',[1]):
            for p in fit(x,scale,cols,torch.tensor([10.])):
                gate = Gate(p)
                self.assertEqual(gate(d['obs'][0,0],1,2,d['extra'][0,0]),gate.predict(x,scale,cols)[0]>0)

    def test_do_not_disturb_hu_pi_and_single_lai(self):
        d = synthetic()
        x = np.repeat(d['obs'][:1,0],6,axis=0)
        x[2,0] = 1
        act = x[:,768:].reshape(-1,24,48)
        act[3,0,8] = 4
        act[4,2,17] = 0
        act[4,2,16] = 4
        act[5,2,2] = 0
        act[5,2,1] = 4
        self.assertEqual(list(actions(x,[2,1,2,2,2,2],np.zeros((6,24)))),[(0,1,2),(1,1,2)])
        self.assertTrue(original(None,1,2,np.zeros(9)))

    def test_real_fork_and_immediate_hu(self):
        start = 90020001
        buf,counts = native.collect(start,20,BOT,3)
        rows = np.frombuffer(buf,np.uint8).reshape(-1,ROW)
        picks = {r[:INPUT].tobytes():int(r[-6]) for r in rows}
        s = []
        for table in np.split(rows,np.cumsum(counts)[:-1]):
            # 仅在测试中定位可覆盖两个分支的座位。动作仍只根据本人观测查找。
            many = (table[:,:34]*(table[:,102:136]>0)).sum(1)>=2
            can = table[:,768:INPUT].reshape(-1,24,48)[:,:,8].any(1)
            matches = table[many] if many.any() else table[can]
            s.append(int(matches[0,-8]) if len(matches) else 0)
        class Fixed:
            aux = True
            def __call__(self,x):
                a = x[:,768:].reshape(-1,24,48).float()
                scores = 10*a[:,:,8]+3*a[:,:,2]+a[:,:,0]
                for i,row in enumerate(x.numpy()):
                    if row.tobytes() in picks:
                        scores[i,picks[row.tobytes()]] = 80
                return scores,None
        s = np.array(s)
        gate = lambda facts:True
        d = play(Fixed(),gate,start,s,3)
        self.assertTrue((d['ids'][:,2]>=0).any())
        self.assertTrue((d['out'][:,:,1,-1]>=0).any())
        for side in (0,1):
            for j,seven in enumerate([None,gate]):
                actual = play(Fixed(),seven,start,s,2,policy=lambda *args:side)
                np.testing.assert_array_equal(actual,d['out'][:,side,j])
        env = native.Batch(1,1,1,True)
        with self.assertRaises(ValueError):
            env.fork_lai(0,0,0)
        self.assertEqual(score(([1,-1,0,0],0,True,True,True,-1),1),[-1,0,0,0,0,0,-1])
