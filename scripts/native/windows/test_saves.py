"""Storage tests for Windows saves. No game installation required."""

import gzip
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from saves import convert, convert_runs, read_save, write_save


class Saves(unittest.TestCase):
    def test_old_frame_index_and_new_capture(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "state-000000.bin"
            dest = path.with_suffix(".bin.gz")
            data = bytes(range(256)) * 500
            path.write_bytes(data)
            self.assertEqual(read_save(path), data)
            convert(path)
            self.assertFalse(path.exists())
            self.assertLess(dest.stat().st_size, len(data))
            self.assertEqual(read_save(path), data)
            self.assertEqual(read_save(dest), data)
            self.assertEqual(gzip.decompress(dest.read_bytes()), data)

    def test_conflict_and_truncation_keep_raw_copy(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "six.bin"
            dest = path.with_suffix(".bin.gz")
            path.write_bytes(b"good")
            write_save(dest, b"other")
            with self.assertRaisesRegex(ValueError, "conflicting"):
                convert(path)
            self.assertEqual(read_save(dest), b"other")
            dest.write_bytes(dest.read_bytes()[:-1])
            with self.assertRaises(EOFError):
                convert(path)
            self.assertEqual(path.read_bytes(), b"good")

    def test_resume_and_skip_unrelated_files(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "standard"
            run.mkdir()
            path = run / "six.bin"
            path.write_bytes(b"opening")
            write_save(run / "six.bin.gz", b"opening")
            other = run / "other.bin"
            other.write_bytes(b"unrelated")
            convert_runs([root, run], 2)
            convert_runs([root], 2)
            self.assertFalse(path.exists())
            self.assertEqual(read_save(path), b"opening")
            self.assertEqual(other.read_bytes(), b"unrelated")


if __name__ == "__main__":
    unittest.main()
