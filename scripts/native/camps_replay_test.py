"""Synthetic opening manager and roster records. No native data required."""
import json
import struct
import unittest

from camps_replay import roster, tribes


class Opening(unittest.TestCase):
    def manager(self):
        data = bytearray(3786)
        struct.pack_into("<5I", data, 0, 5, 63, 6, 1, 1)
        struct.pack_into("<I6IB", data, 289, 1, 15, 63, 31, 0, 1, 3, 1)
        struct.pack_into("<9i", data, 322, 2, 1, 1, 0, 5, 0, 1, 25, 15)
        struct.pack_into("<3i", data, 378, -1, -1, -1)
        struct.pack_into("<3I", data, 3762, 1, 1, 133)
        return data

    def test_active_outpost(self):
        camp, = tribes(self.manager(), {31: "test"})
        self.assertEqual((camp["plot"], camp["boldness"], camp["interval"]), (133, 2, 15))
        self.assertFalse(camp["attack"])
        self.assertEqual(camp["needed"], [0]*4)

    def test_rejects_shifted_history_and_truncation(self):
        data = self.manager()
        data[3770] += 1
        for invalid in [data, data[:-1]]:
            with self.assertRaises(ValueError):
                tribes(invalid, {31: "test"})

    def test_unit_pose_and_roster_completeness(self):
        data = bytearray(85)
        struct.pack_into("<3I", data, 0, 28, 12, 99)
        struct.pack_into("<4i", data, 28, 1, 2, -1, 63)
        struct.pack_into("<5i", data, 65, 10, 2, 0, 256, 1)
        row = dict(kind="unit", id=12, owner=63, iteration=0, file="u")
        end = dict(kind="roster_end", owner=63, records=1, component="unit", complete=True)
        files = {"u": data, "after-components.jsonl": json.dumps(row)}
        with self.assertRaises(ValueError):
            roster(files.__getitem__, {99: "test"}, 100)
        files["after-components.jsonl"] += "\n" + json.dumps(end)
        self.assertEqual(roster(files.__getitem__, {99: "test"}, 100), [["test", 89, 90, 2, 256, 1]])


if __name__ == "__main__":
    unittest.main()
