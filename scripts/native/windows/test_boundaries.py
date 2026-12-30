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
        self.assertEqual(len(save["units"]), 121)
        self.assertEqual(len(save["land"]), 598)
        self.assertEqual(len(save["districts"]), 142)
        self.assertEqual(save["tech"][1]["overflow"], 7393)
        self.assertEqual(save["civic"][0]["queue"], ["CIVIC_MERCANTILISM"])
        self.assertFalse(save["unknown"])
