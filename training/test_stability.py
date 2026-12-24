"""M6 选型、同墙聚合、对手轮换与哈希保护回归。"""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import numpy as np
import torch

import stability_final as final
from bridge import dump
from model import Student
from stability import RUNS, STEPS, select


class StabilityChecks(unittest.TestCase):
    def test_selection_requires_all_steps_prefers_first_on_tie(self):
        rows = [dict(hands=h, score=float(i in (1, 4))) for i,h in enumerate(STEPS)]
        self.assertEqual(select(rows)["hands"], 25000)
        with self.assertRaises(ValueError):
            select(rows[:-1])
        with self.assertRaises(ValueError):
            select([rows[0]]+rows[:-1])

    def test_paired_seed_and_wall(self):
        # 同一墙各模型共享大幅波动。先在各对应墙相减后均值应为常数，不能拆散重抽。
        common = np.array([35., -110., 100., 80.])
        x = dict(a=common)
        for i in (1, 2, 3):
            x[f"b{i}"] = common+i
            x[f"c{i}"] = common+2*i
        selected = {k:x[k]+(1 if k.startswith("b") else 4) for k in RUNS}
        s = final.summarize(x, selected, reps=2000)
        self.assertEqual(s["seed_sd"]["cb"], 1.)
        for k,v in dict(cb=2, new_cb=2.5, selected_cb=5, b_gain=1, c_gain=4,
                        cb1=1, cb2=2, cb3=3, b_a=2, c_a=4, c_new=3).items():
            self.assertEqual(s["intervals"][k]["ci95"], [v,v])
        with self.assertRaises(ValueError):
            final.summarize(dict(x, c3=x["c3"][:-1]), reps=2000)

    def test_model_table_schedule(self):
        start, n = final.MODEL_WALLS
        for order in final.ORDER:
            counts = np.zeros(4, np.int64)
            for w in range(n):
                if final.ORDER[w//4 % 6] == order:
                    counts[(start+w-1) % 4] += 1
            np.testing.assert_array_equal(counts, [n//24]*4)

    def test_model_table_replays_and_rejects_mismatched_cache(self):
        torch.set_num_threads(1)
        torch.manual_seed(17)
        net = Student(True).eval()
        with tempfile.TemporaryDirectory() as tmp, patch.object(final, "MODEL_WALLS", (74010001, 24)), \
                patch.object(final, "check_model", return_value=((net, {}), "same")):
            root = Path(tmp)
            (root/"dev").mkdir()
            (root/"final").mkdir()
            dump(root/"dev/a-l2.json", dict(versions={"test":1}))
            result = final.versus_originals(root, {})
            self.assertEqual(result["games"], 768)
            self.assertEqual(result["intervals"]["cb"]["ci95"], [0.,0.])
            self.assertEqual(result, final.versus_originals(root, {}))
            with patch.object(final, "BOT", 111), self.assertRaises(ValueError):
                final.versus_originals(root, {})


if __name__ == "__main__":
    unittest.main()
