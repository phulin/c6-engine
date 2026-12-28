"""Offline checks for Duel snapshot decoding and order replay comparison."""
from contextlib import redirect_stdout
import io
import json
import struct
import unittest
from pathlib import Path
from unittest.mock import patch

from order_audit import check_rounds, compare, reports, snapshot_players


class Audit(unittest.TestCase):
    def setUp(self):
        n = 44 * 26
        self.data = (struct.pack("<IIIIBI", 1, 6, 1, 0, 1, n)
                     + bytes([1, 1]) + bytes(n - 2)
                     + struct.pack("<6I", 5, 0x11351026, 0, n, 44, n)
                     + struct.pack("<hh", 0, 2) + bytes(2 * n - 4))
        unit = bytearray(93)
        struct.pack_into("<II4s", unit, 0, 28, 131073, b"kind")
        struct.pack_into("<ii", unit, 28, 11, 14)
        struct.pack_into("<I", unit, 40, 1)
        struct.pack_into("<7i", unit, 65, 25, 0, 0, 256, 1, 0, 0)
        self.blobs = {"after-unit-1-131073.bin": bytes(unit)}
        self.rows = [
            dict(kind="unit", owner=63),
            dict(kind="unit", owner=1, id=131073, file="after-unit-1-131073.bin"),
            dict(kind="roster_end", component="unit", owner=1, records=1, complete=True),
        ]

    def decode(self):
        self.blobs["after-components.jsonl"] = "\n".join(map(json.dumps, self.rows)).encode()
        return snapshot_players(self.blobs.__getitem__, self.data, {b"kind": "UNIT_WARRIOR"},
                                [1], 100, "after")

    def test_damaged_survivor_and_obscured_memory(self):
        self.assertEqual(self.decode(), [dict(units=[["warrior", 627, 75, 0, 256, 1, 0]],
                                              visible=[1], discovered=[0, 1])])

    def test_wrong_phase(self):
        self.rows[1]["file"] = "before-unit-1-131073.bin"
        with self.assertRaisesRegex(ValueError, "unexpected unit record"):
            self.decode()

    def test_unfinished_roster(self):
        self.rows.pop()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.decode()

    def test_city_state_patrol_divergence(self):
        player, = self.decode()
        native = [player] * 3 + [dict(player, units=[["warrior", 461, 100, 0, 0, 1, 0]])]
        sim = native[:3] + [dict(player, units=[["warrior", 414, 100, 0, 0, 1, 0]])]
        output = io.StringIO()
        with redirect_stdout(output):
            self.assertFalse(compare("after", native, sim[:2]))
            self.assertFalse(compare("after", native, sim))
        self.assertIn("seat 3 sim units", output.getvalue())

    def test_transient_round_and_missing_boundary(self):
        native = self.decode() * 4
        changed = native[:3] + [dict(native[3], units=[], visible=[])]
        runs = [Path("one"), Path("two")]
        lines = ["C6_AUDIT " + json.dumps(dict(phase=phase, players=players))
                 for phase, players in (("before", native), ("round 1", changed),
                                        ("round 2", native), ("after", native))]
        output = io.StringIO()
        with patch("order_audit.snapshot", return_value=native), redirect_stdout(output):
            self.assertFalse(check_rounds(runs, lines))
            with self.assertRaisesRegex(ValueError, "round 1"):
                check_rounds(runs, lines[:1] + lines[2:])
        for field in ("units", "visible"):
            self.assertIn(f"first {field} divergence round 1 seat 3", output.getvalue())

    def test_reports_and_differences(self):
        native = self.decode()
        frame = dict(phase="after", players=native)
        sim, = reports(["C6_FRAME {}", "C6_AUDIT " + json.dumps(frame)])
        with redirect_stdout(io.StringIO()):
            self.assertTrue(compare("after", native, sim["players"]))
            for field, value in (("units", []), ("visible", [0]), ("discovered", [1, 2])):
                self.assertFalse(compare("after", native, [dict(native[0], **{field: value})]))


if __name__ == "__main__":
    unittest.main()
