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
            decode(b"", {}, {"size": 10}, {}, {})

    @unittest.skipUnless(os.getenv("C6_STANDARD_42"), "private Standard seed 42")
    def test_turn_200(self):
        header, save = frames(Path(os.environ["C6_STANDARD_42"]), turn=200)
        self.assertEqual(header["seed"], 42)
        self.assertEqual(save["random"], [794569203, 20393])
        self.assertEqual(len(save["cities"]), 41)
        self.assertEqual(save["ages"], ["ERA_RENAISSANCE", 177, [1, 1, 0, 0, 0, 0]])
        self.assertEqual(len(save["buildings"]), 179)
        self.assertIn([0, 65536, "BUILDING_ALHAMBRA", 1137, False, 3], save["buildings"])
        government, cards = save["governments"][2]
        self.assertEqual(government, "GOVERNMENT_OLIGARCHY")
        self.assertEqual(cards[3], (4, "POLICY_LIMES"))
        titles, posts = save["governors"][0]
        self.assertEqual(titles, 7)
        self.assertEqual(posts[1], [0, 65536, [30, 31, 32], [(0, 65536, 5)], 0])
        self.assertEqual(len(save["units"]), 121)
        self.assertEqual(len(save["land"]), 598)
        self.assertEqual(len(save["districts"]), 142)
        self.assertEqual(save["tech"][1]["overflow"], 7393)
        self.assertEqual(save["civic"][0]["queue"], ["CIVIC_MERCANTILISM"])
        self.assertEqual(len(save["roads"]), 259)
        self.assertEqual(list(map(len, save["sight"][0])), [1366, 231])
        self.assertEqual(len(save["contacts"]), 76)
        self.assertEqual(len(save["named_places"]), 28)
        self.assertEqual(len(save["named_rivers"]), 18)
        self.assertEqual(sum(u["builds"] for u in save["units"]), 33)
        self.assertFalse(save["unknown"])
        _, next_save = frames(Path(os.environ["C6_STANDARD_42"]), turn=208)
        moksha = next(p for p in next_save["governors"][3][1] if p[2][0] == 12)
        self.assertEqual(moksha[4], 7)

    @unittest.skipUnless(
        os.getenv("C6_STANDARD_42") and os.getenv("C6_NATIVE_REPLAY"),
        "private Standard seed 42 and native_replay binary",
    )
    def test_replay_resynchronizes(self):
        import itertools
        import json
        import subprocess
        import tempfile

        run = Path(os.environ["C6_STANDARD_42"])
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
