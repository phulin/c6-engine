import json
import os
import subprocess
import tempfile
from itertools import islice
import struct
import unittest
from pathlib import Path

from boundaries import decode, frames, research


class BoundaryTest(unittest.TestCase):
    def test_queue_is_unknown_when_version_is_missing(self):
        key = b"tech"
        names = {key: "TECH_POTTERY"}
        vector = struct.pack("<I4s", 1, key)
        account = (vector + b"\x00") * 2 + vector + struct.pack("<i", 56)
        tables = (b"\0" * 24 + account) * 17
        decoded = research(tables, names, names[key], 1)
        self.assertEqual(decoded[0]["values"], [["TECH_POTTERY", False, False, 56]])
        self.assertIsNone(decoded[0]["queue"])
        self.assertIsNone(decoded[0]["overflow"])
        with self.assertRaisesRegex(ValueError, "16 accounts"):
            research(tables[:-len(account)], names, names[key], 1)

    def test_incomplete_file_fails_before_decoding(self):
        with self.assertRaisesRegex(ValueError, "digest"):
            decode(b"", {}, {"size": 10}, {}, {})

    @unittest.skipUnless(os.getenv("C6_STANDARD_42"), "private Standard seed 42")
    def test_turn_200(self):
        header, save = frames(Path(os.environ["C6_STANDARD_42"]), turn=200)
        self.assertEqual(header["seed"], 42)
        self.assertEqual(save["random"], [794569203, 20393])
        self.assertEqual(len(save["cities"]), 41)
        self.assertEqual(len(save["units"]), 121)
        self.assertEqual(len(save["land"]), 598)
        self.assertEqual(len(save["districts"]), 142)
        self.assertEqual(save["tech"][1]["overflow"], 7393)
        self.assertEqual(save["civic"][0]["queue"], ["CIVIC_MERCANTILISM"])
        self.assertFalse(save["unknown"])

    @unittest.skipUnless(os.getenv("C6_STANDARD_42") and os.getenv("C6_REPLAY"),
                         "private Standard seed 42 and native_replay binary")
    def test_action_and_save_divergences_are_local(self):
        run = Path(os.environ["C6_STANDARD_42"])
        samples = list(islice(frames(run), 6))
        end = samples[-1]["event_index"]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("game.jsonl", "units.jsonl"):
                with (run / name).open() as src, (root / name).open("w") as dest:
                    for line in src:
                        if json.loads(line)["event_index"] > end:
                            break
                        dest.write(line)

            def replay():
                saves = root / "saves"
                saves.write_text("".join(json.dumps(s) + "\n" for s in samples))
                return subprocess.run([os.environ["C6_REPLAY"], root, saves],
                                      text=True, capture_output=True)

            clean = replay()
            self.assertEqual(clean.returncode, 0, clean.stderr)
            units = root / "units.jsonl"
            rows = units.read_text().splitlines()
            first = json.loads(rows[0])
            first["after"]["moves"] += 1
            rows[0] = json.dumps(first)
            units.write_text("\n".join(rows) + "\n")
            for u in samples[2]["units"]:
                if u["x"] >= 0:
                    u["damage"] += 1
            bad = replay()
            self.assertNotEqual(bad.returncode, 0)
            self.assertIn("seed 42 turn 1 action 25 restore_moves unit 0/65536 moves", bad.stderr)
            self.assertRegex(bad.stderr, r"turn 2 save .* unit .+ damage expected")
            self.assertIn("intervals 4 without checks 0", bad.stdout)
