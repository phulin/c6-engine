"""Synthetic opening manager and roster records. No native data required."""
import json
import struct
import unittest
from pathlib import Path
from unittest.mock import patch

from camps_replay import compare, replay, roster, tribes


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
        self.assertEqual(camp["needed"], [])

    def test_recruitment_queue_shifts_operations_and_next_camp(self):
        data = self.manager()
        second = data[293:3762]
        struct.pack_into("<3I", second, 12, 1, 2, 3)
        struct.pack_into("<ii", second, 49, 1, 9)
        data[3762:] = second + struct.pack("<8I", 2, 1, 133, 1, 134, 0, 0, 0)
        struct.pack_into("<II", data, 12, 2, 2)
        struct.pack_into("<I", data, 289, 2)
        struct.pack_into("<iii", data, 326, 0, 1, 4)
        struct.pack_into("<i", data, 354, 2)
        tags = ["CLASS_LIGHT_CAVALRY"] * 2 + ["CLASS_MOBILE_RANGED"]
        struct.pack_into("<4i", data, 374, len(tags), 65536, 131073, -1)
        data[378:378] = b"".join(struct.pack("<I", len(t)) + t.encode() for t in tags)
        first, last = tribes(data, {31: "test"})
        self.assertEqual(first["needed"], tags)
        self.assertEqual((first["interval"], first["scout_turns"]), (2, 4))
        self.assertTrue(first["attack"] and first["scouting"])
        self.assertFalse(first["assault"])
        self.assertEqual((last["military_count"], last["scout_turns"]), (1, 0))
        self.assertEqual(last["plot"], 134)

    def test_rejects_invalid_spawn_vectors(self):
        for count, length, tag in [(2, 11, b"CLASS_MELEE"), (1, 5000, b"CLASS_MELEE"),
                                   (1, 0, b""), (1, 7, b"CLASS_\xff"), (1, 7, b"CLASS_ "),
                                   (0, 0, b""), (0xffffffff, 1, b"x")]:
            with self.subTest(count=count, length=length, tag=tag):
                data = self.manager()
                struct.pack_into("<I", data, 374, count)
                data[378:378] = struct.pack("<I", length) + tag
                with self.assertRaises(ValueError):
                    tribes(data, {31: "test"})

    def test_rejects_shifted_history_and_truncation(self):
        data = self.manager()
        data[3770] += 1
        for invalid in [data, data[:-1]]:
            with self.assertRaises(ValueError):
                tribes(invalid, {31: "test"})

    @patch("camps_replay.reader", return_value=lambda key: b"opening")
    @patch("camps_replay.capture", return_value=(2, ["draw"]))
    @patch("camps_replay.subprocess.run")
    def test_partial_replay_preserves_prefix_and_fails_audit(self, run, capture, reader):
        path = Path("orders")
        run.return_value.stdout = 'C6_CAMPS {"turn":1}\nC6_CAMPS {"turn":2}\n'
        run.return_value.returncode = 1
        data, success = replay(path)
        self.assertFalse(success)
        self.assertFalse(compare(path, *data))
        capture.return_value = (1, ["draw"])
        with patch("camps_replay.native", return_value={}):
            self.assertTrue(compare(path, *data))
        capture.return_value = (2, ["draw"])
        run.return_value.returncode = 0
        with self.assertRaises(ValueError):
            replay(path)

    def test_unit_pose_and_roster_completeness(self):
        data = bytearray(93)
        struct.pack_into("<3I", data, 0, 28, 12, 99)
        struct.pack_into("<4i", data, 28, 1, 2, -1, 63)
        struct.pack_into("<7i", data, 65, 10, 2, 0, 256, 1, 0, 3)
        row = dict(kind="unit", id=12, owner=63, iteration=0, file="after-unit-63-12.bin")
        end = dict(kind="roster_end", owner=63, records=1, component="unit", complete=True)
        files = {row["file"]: data, "after-components.jsonl": json.dumps(row)}
        with self.assertRaises(ValueError):
            roster(files.__getitem__, {99: "test"}, 100)
        files["after-components.jsonl"] += "\n" + json.dumps(end)
        self.assertEqual(roster(files.__getitem__, {99: "test"}, 100), [["test", 89, 90, 2, 256, 1, 3]])
        files["after-components.jsonl"] += "\n" + json.dumps(row)
        with self.assertRaises(ValueError):
            roster(files.__getitem__, {99: "test"}, 100)


if __name__ == "__main__":
    unittest.main()
