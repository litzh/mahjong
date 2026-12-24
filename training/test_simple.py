"""M11 尾批、口径、分组、重复未来和非劣性判断。"""
import unittest
from unittest.mock import patch

import numpy as np
import torch

from lai_collect import block
from simple_eval import ci_metrics,decision,label_groups,part,summarize
from simple_exceptions import choose,stats
from simple_groups import grouped
from simple_replay import extra_mask,rare
from simple_walls import MARGIN,START,WALLS,rule,spans
from test_three import dummy,toy
from three_fit import fit


class TestSimple(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        torch.set_num_threads(1)

    def test_exact_walls_and_partial_batch(self):
        self.assertEqual(sum(n for i,n in spans()),WALLS)
        self.assertEqual(spans()[-1],(99328,672))
        self.assertEqual([i for i,n in spans()],list(range(0,100000,1024)))
        class Fixed:
            aux=True
            def __call__(self,x):
                a=x[:,768:].reshape(-1,24,48).float()
                return 10*a[:,:,8]+3*a[:,:,2]+a[:,:,0],None
        start=170000001
        d=block(Fixed(),None,'test',start,3,2,width=2)
        self.assertEqual(d['ids'].shape,(3,4,7))
        np.testing.assert_array_equal(d['ids'][:,0,0],np.arange(start,start+3))
        np.testing.assert_array_equal(d['l2'][:,:,0].sum(1),[0,0,0])

    def test_rule_and_initial(self):
        x=dummy()['obs'][0]
        for held in (2,3,4):
            x[0]=held
            for initial in range(5):
                expected=not (held==initial and held>=3)
                self.assertEqual(rule(x,1,2,[0.],initial),expected)
                self.assertFalse(rule(x,2,1,[0.],initial))
                self.assertFalse(rule(x,1,2,[-1.],initial))

    def test_groups_and_replays(self):
        d=toy()
        d['obs'][0,0,681]=1
        d['ids'][:,:,0]+=START-1
        d['initial'][1,0]=2
        d['out']=d['out'][:,:,0]
        with patch('simple_eval.opening',return_value=d['initial']):
            z=part(d,dict(model=fit(dummy()),margin=3))
        groups=label_groups(z)
        self.assertTrue(groups['start3_open'][0,0] and groups['later3_closed'][1,0])
        r=summarize(z,500)
        self.assertEqual(r['counts']['disagree'],1)
        self.assertEqual(r['ci']['m11_m10']['mean'],-15/16)
        self.assertEqual(r['ci']['m11_m7']['mean'],0.)
        self.assertEqual(r['ci']['extend_later_keep']['mean'],-3/16)
        c=rare(d)
        self.assertEqual(extra_mask(c).tolist(),[True,False])
        c['out']=np.repeat(c['out'][:,None],32,axis=1)
        c['out'][0,1:,0,1,0]=96
        rows={k:v[z['held']>=3] for k,v in z.items()}
        g=grouped(c,rows,'future',500)
        self.assertAlmostEqual(g['groups']['start3_open']['ci']['original']['mean'],-15.)
        self.assertAlmostEqual(g['groups']['start3_open']['ci']['mean']['mean'],.5)
        self.assertAlmostEqual(g['whole']['m11_m10']['mean'],.5/(WALLS*4))
        self.assertAlmostEqual(g['groups']['later3_closed']['ci']['mean']['mean'],3.)

    def test_resample_by_wall(self):
        x=np.array([1.,2.,0.,0.,1.,2.])
        d=np.array([1,2,0,0,1,2])
        r=ci_metrics(dict(stable=(x,d),missing=(x*0,d*0)),500)
        self.assertIsNone(r['missing'])
        self.assertEqual(r['stable']['ci95'],[1.,1.])
        self.assertEqual(r['stable']['walls'],4)
        sparse=ci_metrics(dict(one=(x[:1],d[:1])),500,extra_zeros=100)
        self.assertLess(sparse['one']['valid'],500)
        self.assertEqual(sparse['one']['ci95'],[1.,1.])
        self.assertFalse(decision(dict(lower95=-MARGIN))[str(MARGIN)])
        self.assertTrue(decision(dict(lower95=-.0099))[str(MARGIN)])
        self.assertFalse(decision(dict(lower95=0.))['0.0'])

    def test_all_three_categories(self):
        z=dict(initial=np.array([3,2,4,4,3,3]),held=np.array([3,3,3,4,4,2]),
               opened=np.array([1,1,0,1,0,0],bool),simple=np.zeros(6,bool),ten=np.zeros(6,bool))
        g=label_groups(z)
        for i,key in enumerate(('start3_open','later3_open','from4','start4','later4')):
            self.assertEqual(np.flatnonzero(g[key]).tolist(),[i])
        z['ten'][3]=True
        with self.assertRaises(ValueError):
            label_groups(z)

    def test_exception_requires_distinct_walls(self):
        n=24
        ids=np.zeros((n,7),int)
        ids[:,0]=np.arange(n)
        out=np.zeros((n,32,2,2,7),int)
        out[:,:,1,1,0]=12
        z=dict(simple=np.zeros(n,bool))
        arms=dict(none=z['simple'],keep=np.ones(n,bool))
        sample=dict(ids=ids,out=out)
        record=stats(sample,z,arms,500)
        self.assertEqual(choose(record),'keep')
        self.assertAlmostEqual(record['arms']['keep']['mean']['mean'],2.)
        ids[:,0]//=2
        self.assertIsNone(choose(stats(sample,z,arms,500)))
        ids[:,0]=np.arange(n)
        out[:]=0
        out[0,:,1,1,0]=600
        self.assertIsNone(choose(stats(sample,z,arms,500)))
