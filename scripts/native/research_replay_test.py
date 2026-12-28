"""Synthetic XP2 research arrays and active-order frames."""
from collections import Counter
from contextlib import redirect_stdout
import io
import json
import struct
import unittest

from research_replay import compare, tree


class ResearchReplay(unittest.TestCase):
    def test_block_requires_three_matching_catalogs(self):
        keys = [("TECH_A", -4), ("TECH_B", 10)]
        flags = struct.pack("<iiBiB", 2, -4, 1, 10, 0)
        progress = struct.pack("<iiiii", 2, -4, 0, 10, 511)
        block = flags * 2 + progress
        self.assertEqual(tree(block, keys), {"TECH_A": (True, True, 0), "TECH_B": (False, False, 511)})
        for data in (block + block, block[:-1], flags + flags.replace(b"\n", b".") + progress):
            with self.assertRaises(ValueError):
                tree(data, keys)

    def test_same_counts_wrong_identity_boost_date_or_fraction(self):
        stats = [((1, 0), [0, 0, 0, 0]), ((2, 0), [0, 0, 1, 0])]
        final = [{"TECH_A": (True, False, 0), "CIVIC_B": (False, True, 1)}]
        expected = Counter([(1, 0, "CIVIC_B", "Unstarted")])

        def frame(turn, phase, completed, progress):
            return "C6_RESEARCH " + json.dumps(dict(turn=turn, owner=0, phase=phase,
                completed=completed, boosted=list(progress), progress=progress))

        start = frame(1, "start", [], {})
        end = frame(1, "end", [], {"CIVIC_B": 25})
        last = frame(2, "start", ["TECH_A"], {"CIVIC_B": 25})
        with redirect_stdout(io.StringIO()):
            self.assertTrue(compare(stats, expected, final, [start, end, last]))
            for frames in ([start, end, last.replace("TECH_A", "TECH_C")],
                           [start, frame(1, "end", [], {}), last],
                           [start, end, last.replace("25", "24")]):
                self.assertFalse(compare(stats, expected, final, frames))
            with self.assertRaises(ValueError):
                compare(stats, expected, final, [start, end])


if __name__ == "__main__":
    unittest.main()
