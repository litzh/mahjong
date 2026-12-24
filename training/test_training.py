"""检查模型输入与训练标签隔离、强制动作过滤、掩码和批量接口。"""
import unittest
import numpy as np
import torch
from bridge import native, STATE, INPUT, ROW, ACTION, MAX_ACTIONS
from model import Student
from train import targets


class TrainingChecks(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        torch.set_num_threads(1)
        torch.manual_seed(1)
        buf, _ = native.collect(21, 2, 42, 2)
        cls.rows = torch.from_numpy(np.frombuffer(buf, np.uint8).reshape(-1, ROW).copy())

    def test_model_cannot_read_labels_or_net_score(self):
        rows = self.rows
        self.assertTrue((rows[:, -7] >= 2).all())
        torch.testing.assert_close(targets(rows).sum(1), torch.ones(len(rows)))
        for aux in [True, False]:
            net = Student(aux).eval()
            changed = rows.clone()
            changed[:, INPUT:] = 255
            if not aux:
                changed[:, STATE:INPUT].reshape(-1, MAX_ACTIONS, ACTION)[:, :, 36:] = 255
            logits, value = net(rows)
            logits2, value2 = net(changed)
            torch.testing.assert_close(logits, logits2)
            torch.testing.assert_close(value, value2)
            legal = torch.arange(MAX_ACTIONS)[None, :] < rows[:, -7, None]
            self.assertTrue((logits[~legal] == -1e6).all())
            self.assertTrue((targets(rows)[~legal] == 0).all())
            self.assertTrue(torch.isfinite(value).all())

    def test_active_batch_completes_and_rejects_bad_index(self):
        env = native.Batch(21, 3, 2, False)
        orig = env.frame()
        with self.assertRaises(ValueError):
            env.step([MAX_ACTIONS] * len(orig[1]))
        self.assertEqual(env.frame(), orig)
        blob, actors, scores = orig
        while actors:
            self.assertEqual(len(blob), INPUT*len(actors))
            blob, actors, scores = env.step([0]*len(actors))
        self.assertTrue(all(sum(v) == 0 for v in scores))


if __name__ == "__main__":
    unittest.main()
