"""M7 单次过和的分支、分母、信息隔离与决策回归。"""
import unittest
from unittest.mock import patch

import numpy as np
import torch

from small_collect import BOT, native, play, layout, l2
from bridge import INPUT, ROW
from small_data import validate
from small_fit import Gate, fit, samples, summarize
from small_eval import intervals, select, summary


class SmallChecks(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        torch.set_num_threads(1)

    def test_precondition_and_hidden_scores(self):
        for roles in (None,[[2,2,2,2]]):
            batch = native.Batch(401,1,1,True,roles,17)
            with self.assertRaises(ValueError):
                batch.small_option(0)
            with self.assertRaises(ValueError):
                batch.immediate(0)
            if roles is None:
                with self.assertRaises(ValueError):
                    batch.results()

    def test_one_change_and_real_replay(self):
        # 以同种子 L2 的合法示范动作作确定性模型，检查未干预侧还原整桌 L2。
        start, n = 80010001, 12
        buf, counts = native.collect(start,n,BOT,3)
        rows = np.frombuffer(buf,np.uint8).reshape(-1,ROW)
        choices = {r[:INPUT].tobytes():int(r[-6]) for r in rows}
        s = []
        for game in np.split(rows,np.cumsum(counts)[:-1]):
            hu = game[np.any(game[:,768:INPUT].reshape(-1,24,48)[:,:,8],axis=1)]
            s.append(int(hu[0,-8]) if len(hu) else 0)
        s = np.array(s)
        class Player:
            aux = True
            def __call__(self, rows):
                scores = rows[:,768:].reshape(-1,24,48)[:,:,8].float()
                for i,r in enumerate(rows.numpy()):
                    if r.tobytes() in choices:
                        scores[i,choices[r.tobytes()]] = 8
                return scores,None
        paired = play(Player(),start,s,3)
        base = play(Player(),start,s,2,lambda x:False)
        changed = play(Player(),start,s,1,lambda x:True)
        np.testing.assert_array_equal(base[:,-3:],l2(start,n,3)[np.arange(n),s])
        self.assertTrue((paired[:,3]>=0).any())
        np.testing.assert_array_equal(base[:,:-6],paired[:,:-6])
        np.testing.assert_array_equal(base[:,-3:],paired[:,-6:-3])
        np.testing.assert_array_equal(changed[:,-3:],paired[:,-3:])

    @staticmethod
    def fake():
        ids = np.zeros((4,4,5),dtype=np.int64)
        ids[:,:,0] = np.arange(1,5)[:,None]
        ids[:,:,1] = np.arange(4)
        ids[:,:,3:] = -1
        ids[:2,:2,2:] = [9,1,0]
        v = np.zeros((4,4,3),dtype=np.int64)
        w = v.copy()
        w[:2,:2,0] = [[60,-120],[120,-60]]
        x = np.zeros((4,4,25),dtype=np.int64)
        x[:2,:2,:2] = [100,45]
        x[:2,:2,10] = 70
        x[:2,:2,16] = 300
        return dict(ids=ids, x=x, base=v, other=w, l2=v.copy())

    def test_weights_and_archive_guards(self):
        layout()
        d = self.fake()
        self.assertEqual(validate(d,1,4,True),4)
        with self.assertRaises(ValueError):
            validate(d,2,4,True)
        take = d['other'][:,:,0] > 0
        r = summary(d,take.astype(float),take,200)
        self.assertEqual(r['ci']['take']['mean'],15.)
        self.assertEqual(r['ci']['keep']['mean'],-15.)
        self.assertEqual(r['ci']['m7_a']['mean'],30/16)
        self.assertEqual(r['ci']['m7_ratio']['mean'],0)
        take[3,3] = True
        with self.assertRaises(ValueError):
            select(d,take)
        d['other'][3,3,0] = 6
        with self.assertRaises(ValueError):
            validate(d,1,4,True)

    def test_whole_wall_resampling(self):
        m = dict(same=(np.array([30.,10.,0.]),np.array([3,1,0])),
                 empty=(np.zeros(3),np.zeros(3)))
        r = intervals(m,300)
        self.assertEqual(r['same']['ci95'],[10.,10.])
        self.assertIsNone(r['empty'])

    def test_gate_never_reads_outcome(self):
        d = self.fake()
        x,y = samples(d)
        with patch('small_fit.SEEDS',[2]),patch('small_fit.EPOCHS',(1,)):
            fits = list(fit(x,y))
        d['other'] *= -1
        d['ids'][:,:,0] += 90000000
        updated,_ = samples(d)
        for f in fits:
            g = Gate(f)
            p = g.predict(x)
            torch.testing.assert_close(p,g.predict(updated))
            self.assertEqual(g(x[0].tolist()),p[0].item()>0)
        self.assertEqual(summarize(torch.tensor([0.,1.]),torch.tensor([20.,30.]))['take'],1)
