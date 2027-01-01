import os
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
            decode(b"", {}, {"size": 10}, {}, {}, (0, 0))

    @unittest.skipUnless(os.getenv("C6_STANDARD_52"), "private Standard seed 52")
    def test_opening_research_tree(self):
        from boundaries import catalog
        from game import research_tree
        from saves import read_save

        run = Path(os.environ["C6_STANDARD_52"])
        names, *_ = catalog(run)
        tree = research_tree(read_save(run / "state-000000.bin.gz"), names)
        self.assertEqual(len(tree["techs"]), 77)
        self.assertEqual(len(tree["civics"]), 61)
        self.assertIn(("CIVIC_INFORMATION_WARFARE", 3300, ["CIVIC_CULTURAL_HEGEMONY"]), tree["civics"])

    @unittest.skipUnless(os.getenv("C6_STANDARD_52"), "private Standard seed 52")
    def test_opening(self):
        import itertools
        from openings import LEADERS

        header, start, second = itertools.islice(frames(Path(os.environ["C6_STANDARD_52"])), 3)
        self.assertEqual((header["seed"], header["map_seed"]), (52, 52))
        self.assertTrue(header["installed"])
        self.assertEqual(
            [f'{s["civ"]}/{s["leader"]}' for s in header["seats"][:6]],
            LEADERS[52].split(),
        )
        self.assertEqual(start["random"], [2365425062, 2334])
        self.assertEqual(len(start["units"]), 39)
        self.assertEqual(len(start["named_rivers"]), 8)
        self.assertEqual(second["random"], [2814794042, 2362])
        self.assertEqual(len(second["cities"]), 15)
        self.assertEqual(len(second["units"]), 32)
        self.assertEqual(len(second["land"]), 105)
        self.assertFalse(start["unknown"] or second["unknown"])

    @unittest.skipUnless(
        os.getenv("C6_STANDARD_52") and os.getenv("C6_NATIVE_REPLAY"),
        "private Standard seed 52 and native_replay binary",
    )
    def test_continuous_replay_detects_wrong_callback_return(self):
        import json
        import subprocess
        import tempfile

        run = Path(os.environ["C6_STANDARD_52"])
        with tempfile.TemporaryDirectory() as tmp:
            frames_seen = 0
            with (run / "game.jsonl").open() as src, (Path(tmp) / "game.jsonl").open("w") as dst:
                for line in src:
                    row = json.loads(line)
                    frames_seen += row["kind"] == "frame"
                    if row["kind"] == "reaction_end":
                        scope = row["scope"]
                        row["scope"] += 1
                        print(json.dumps(row), file=dst)
                        break
                    dst.write(line)
                else:
                    self.fail("missing controller reactions")
            root = Path(tmp)
            with (run / "boundaries.jsonl").open() as src, (root / "boundaries.jsonl").open("w") as dst:
                for _ in range(1 + frames_seen):
                    dst.write(next(src))
            runner = os.environ["C6_NATIVE_REPLAY"]
            subprocess.run([runner, "--compile", root], check=True, capture_output=True)
            (root / "game.jsonl").unlink()
            (root / "boundaries.jsonl").unlink()
            result = subprocess.run(
                [runner, "--from-start", root],
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(f"expected reaction {scope} at", result.stderr)

            archive = root / "game.c6replay"
            with archive.open("r+b") as output:
                output.truncate(12)
            result = subprocess.run([runner, "--from-start", archive], capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("invalid replay", result.stderr)

    @unittest.skipUnless(
        os.getenv("C6_STANDARD_52") and os.getenv("C6_NATIVE_REPLAY"),
        "private Standard seed 52 and native_replay binary",
    )
    def test_replay_resynchronizes(self):
        import itertools
        import json
        import subprocess
        import tempfile

        run = Path(os.environ["C6_STANDARD_52"])
        header, *saves = itertools.islice(frames(run), 6)
        saves[-1]["terminal"] = True
        end = saves[-1]["event_index"]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("units.jsonl", "game.jsonl", "draws.txt"):
                with (run / name).open() as src, (root / name).open("w") as dst:
                    for line in src:
                        if name == "draws.txt":
                            if int(line.split()[0]) > end:
                                break
                            dst.write(line)
                            continue
                        row = json.loads(line)
                        if row["event_index"] > end:
                            break
                        if row["event_index"] == end:
                            row["terminal"] = True
                        if name == "units.jsonl" and row["event_index"] == 25:
                            self.assertEqual(row["name"], "restore_moves")
                            row["after"]["moves"] += 1
                        print(json.dumps(row), file=dst)

            def replay():
                path = root / "boundaries.jsonl"
                with path.open("w") as dst:
                    for row in [header, *saves]:
                        print(json.dumps(row), file=dst)
                result = subprocess.run(
                    [os.environ["C6_NATIVE_REPLAY"], root, path],
                    capture_output=True, text=True,
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertTrue(result.stdout, result.stderr)
                *diffs, tail = map(json.loads, result.stdout.splitlines())
                return diffs, tail["summary"]

            saves[2]["cities"][0][3] += 1
            diffs, summary = replay()
            fields = {(d["event"], d["field"]) for d in diffs}
            self.assertIn((25, "moves"), fields)
            self.assertIn((saves[2]["event_index"], "population"), fields)
            self.assertEqual(summary["intervals"], 4)
            self.assertGreater(summary["counts"]["operation_start"]["compared"], 0)
            self.assertFalse(any(d["event"] == saves[4]["event_index"] for d in diffs))
            self.assertEqual(summary["counts"]["save_fields"]["divergent"], 0)
            # An unreadable save invalidates its two neighbors. No bridging.
            saves[2] = {"kind": "error", "error": "invalid digest"}
            _, summary = replay()
            self.assertEqual((summary["intervals"], summary["skipped"]), (2, 2))

    def test_align_routes_after_extra_native_event(self):
        import json
        import tempfile

        from boundaries import align_routes

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            detail = root / "detail"
            detail.mkdir()
            for folder, event in ((root, 10), (detail, 11)):
                (folder / "draws.txt").write_text(f"{event} 42 3 5 site label\n")
                (folder / "native.jsonl").write_text(
                    '{"name":"unit_operation","event_index":%s,"unit":17}\n' % event
                )
            (detail / "routes.jsonl").write_text('{"action":11,"path":[[0,0,1,0,0]]}\n')
            output = root / "aligned.jsonl"
            self.assertEqual(align_routes(root, detail, output), 1)
            self.assertEqual(json.loads(output.read_text())["action"], 10)
            (detail / "native.jsonl").write_text(
                '{"name":"unit_operation","event_index":11,"unit":18}\n'
            )
            with self.assertRaisesRegex(ValueError, "different input"):
                align_routes(root, detail, root / "bad.jsonl")
