"""Synthetic NPC decisions and native rolls with command-time gaps."""
import json
import unittest

from npc_draws import compare


class NpcDraws(unittest.TestCase):
    trace = ["C6_RNG_TRACE " + json.dumps(dict(sequence=i, stream=0, before=[0, i],
                                                bound=b, result=r))
             for i, (b, r) in enumerate([(5, 1), (6, 4), (8, 0), (100, 50), (3, 2)])]
    lines = ["npc 0 PlayerId(2) Skip rng=1 decision draws []",
             "npc 1 PlayerId(4) Move rng=1 decision draws [(6, 4), (8, 0)]",
             "npc 2 PlayerId(4) Move rng=4 decision draws [(3, 2)]",
             "executed major=2/2 npc=3"]

    def test_pre_execution_index_and_gaps(self):
        self.assertEqual(compare(self.trace, self.lines), (True, "3 NPC draws match across 3 decisions"))

    def test_same_count_and_result_different_bound(self):
        lines = [s.replace("(8, 0)", "(7, 0)") for s in self.lines]
        ok, msg = compare(self.trace, lines)
        self.assertFalse(ok)
        self.assertIn("rng=2 (draw #3), npc 1", msg)
        self.assertIn("native=(8, 0) sim=(7, 0)", msg)

    def test_result_and_trace_overrun(self):
        lines = [s.replace("(6, 4)", "(6, 3)") for s in self.lines]
        self.assertFalse(compare(self.trace, lines)[0])
        self.assertFalse(compare(self.trace[:-1], self.lines)[0])

    def test_missing_decisions_or_summary(self):
        for lines in (self.lines[1:], self.lines[:-1]):
            with self.assertRaises(ValueError):
                compare(self.trace, lines)


if __name__ == "__main__":
    unittest.main()
