"""Read raw or gzip Windows saves and convert older recording directories."""

import argparse
import gzip
import os
import re
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import NamedTemporaryFile


def read_save(path):
    """Old frame indexes keep their original .bin names after conversion."""
    if path.suffix != ".gz":
        try:
            return path.read_bytes()
        except FileNotFoundError:
            path = path.with_suffix(path.suffix + ".gz")
    with gzip.open(path, "rb") as stream:
        return stream.read()


def write_save(path, data):
    """Publish a complete .gz exactly once, after verifying the stored bytes."""
    if path.suffix != ".gz":
        raise ValueError("expected a .gz save path")
    with NamedTemporaryFile(dir=path.parent, suffix=".gz") as tmp:
        with gzip.GzipFile(
            filename="", fileobj=tmp, mode="wb", compresslevel=1, mtime=0
        ) as f:
            f.write(data)
        tmp.flush()
        if read_save(Path(tmp.name)) != data:
            raise ValueError(f"failed to verify {path}")
        os.link(tmp.name, path)


def convert(path):
    before = path.stat()
    data = path.read_bytes()
    dest = path.with_suffix(".bin.gz")
    try:
        write_save(dest, data)
    except FileExistsError:
        if dest.is_symlink() or read_save(dest) != data:
            raise ValueError(f"conflicting save {dest}") from None
    after = path.stat()
    if (before.st_ino, before.st_size, before.st_mtime_ns) != (
        after.st_ino,
        after.st_size,
        after.st_mtime_ns,
    ):
        raise ValueError(f"save changed during conversion: {path}")
    path.unlink()
    return len(data), dest.stat().st_size


def convert_runs(roots, jobs):
    paths = sorted(
        {
            path
            for root in roots
            for path in root.rglob("*.bin")
            if re.fullmatch(r"six\.bin|state-[0-9]{6}\.bin", path.name)
            and path.is_file()
            and not path.is_symlink()
        }
    )
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        sizes = list(pool.map(convert, paths))
    raw = sum(a for a, _ in sizes)
    stored = sum(b for _, b in sizes)
    print(f"Verified {len(paths)} saves, {raw:,} bytes -> {stored:,} bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "directories", type=Path, nargs="+", help="completed recordings only"
    )
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args()
    convert_runs(args.directories, args.jobs)
