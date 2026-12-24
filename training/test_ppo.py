"""PPO 奖励、裁剪、评测隔离和 CPU 续训回归。"""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest

import numpy as np
import torch

from audit_ppo import audit
from bridge import SCHEMA
from compare_ppo import paired
from evaluate import check_walls
from model import ARCH, Student
from ppo import gae, learner_seats, objective, run
from pool import POOL, layout


class PPOChecks(unittest.TestCase):
    def test_gae_interleaved(self):
        game = np.array([0, 1, 0, 1, 0])
        v = np.array([0., -.5, .4, -.2, .2], np.float32)
        for lam, expected in [(0., [.4, -.2, .2, -1, 1]), (.5, [.5, -.6, .6, -1, 1]),
                              (1., [1, -1, 1, -1, 1])]:
            adv, ret = gae(game, v, [1., -1., 3.], lam)
            np.testing.assert_allclose(ret, expected, atol=1e-6)
            np.testing.assert_allclose(adv, expected-v, atol=1e-6)

    def test_clipping_in_both_directions(self):
        # 两个受到裁剪，另外两个在不利方向，梯度仍须生效。
        logits = torch.tensor([[0., 0., -1.e6]]*4, requires_grad=True)
        ratio = torch.tensor([1.5, .6, .6, 1.5])
        loss, m = objective(logits, torch.zeros(4), torch.zeros(4, dtype=torch.long),
                            (.5/ratio).log(), torch.tensor([1., -1., 1., -1.]), torch.ones(4),
                            dict(clip=.2, value_coef=.5, entropy_coef=0.))
        self.assertAlmostEqual(m[0].item(), -(1.2-.8+.6-1.5)/4, places=6)
        self.assertAlmostEqual(loss.item(), m[0].item()+.5)
        self.assertAlmostEqual(m[2].item(), np.log(2))
        self.assertEqual(m[4], 1.)
        loss.backward()
        self.assertTrue((logits.grad[:2] == 0).all())
        self.assertTrue((logits.grad[:, 2] == 0).all())
        self.assertLess(logits.grad[2, 0], 0)
        self.assertGreater(logits.grad[3, 0], 0)

    def test_seat_rotation(self):
        s = np.concatenate([learner_seats(i, 625) for i in range(0, 100000, 625)])
        np.testing.assert_array_equal(np.bincount(s*4+np.arange(len(s)) % 4), [6250]*16)

    def test_holdout_and_resampling(self):
        meta = dict(data=dict(start=10, hands=10), ppo=dict(start=30, hands=20))
        for start in [1, 10, 19, 21, 39, 49]:
            with self.assertRaises(ValueError):
                check_walls(meta, start, 10)
        check_walls(meta, 20, 10)
        check_walls(meta, 50, 10)
        self.assertEqual(paired([7., 7.])["ci95"], [7., 7.])

    def test_resume(self):
        self.check_resume(False)

    def test_mixed_resume(self):
        self.check_resume(True)

    def test_pool_schedule(self):
        cfg = dict(seed=20261225, per_round=625, pool=POOL)
        for offset in (0, 12500, 13125, 99375):
            seats = learner_seats(offset, 625)
            group, roles, prior = layout(cfg, offset, seats)
            self.assertIn(prior, [0, *range(12500, offset, 12500)])
            self.assertTrue((roles[np.arange(625), seats] == 0).all())
            self.assertTrue((roles[group == 0] == 0).all())
            self.assertTrue(((roles[group == 1] == 2).sum(1) >= 1).all())
            self.assertTrue(((roles[group == 1] >= 3).sum(1) >= 1).all())
            self.assertTrue(((roles[group == 2] == -1).sum(1) == 1).all())
            self.assertTrue(((roles[group == 3] == 1).sum(1) == 3).all())
            self.assertTrue(((roles >= -1) & (roles <= 6)).all())
        self.assertEqual(layout(cfg, 13125, learner_seats(13125, 625))[2], 12500)

    def check_resume(self, mixed):
        torch.set_num_threads(1)
        torch.manual_seed(71)
        cfg = dict(device="cpu", hands=9, start=50001, seed=2026, workers=2, tables=3,
                   per_round=5, batch=32, epochs=2, lr=1e-4, clip=.2, lam=.95, gamma=1.,
                   grad_clip=.5, value_coef=.5, entropy_coef=.01)
        if mixed:
            cfg.update(pool=POOL, hands=40, per_round=20, tables=10)
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stdout(io.StringIO()):
            parent, full, split = (Path(tmp)/name for name in ("a.pt", "full", "split"))
            data = dict(ruleset="wuhan-2025-v0.4", start=10, hands=5)
            torch.save(dict(schema=SCHEMA, arch=ARCH, aux=True, data=data,
                            weights=Student(True).state_dict()), parent)
            run(parent, full, cfg)
            run(parent, split, cfg, stop_after=1)
            with self.assertRaises(ValueError):
                run(parent, split, dict(cfg, seed=2), resume=True)
            run(parent, split, cfg, resume=True)
            (split/"training.json").unlink()
            run(parent, split, cfg, resume=True)
            self.assertEqual(json.loads((split/"training.json").read_text())["total"]["hands"], cfg["hands"])
            ck1, ck2 = (torch.load(path/"latest.pt", weights_only=True) for path in (full, split))
            self.assertTrue(torch.equal(ck1["rng"], ck2["rng"]))
            for k, w in ck1["weights"].items():
                self.assertTrue(torch.equal(w, ck2["weights"][k]), k)
            with np.load(full/"trajectories/0002.npz") as a, np.load(split/"trajectories/0002.npz") as b:
                for k in a.files:
                    np.testing.assert_array_equal(a[k], b[k])
            self.assertEqual(audit(parent, split)["hands"], cfg["hands"])


if __name__ == "__main__":
    unittest.main()
