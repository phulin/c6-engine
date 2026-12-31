"""Reopen a verified full-state frame using the same Windows DLL and compare its roster."""

import argparse
import hashlib
import json
import shutil
from pathlib import Path
from tempfile import TemporaryDirectory

from audit import XP2, check
from capture import BUILD, launch
from saves import read_save, write_save


def reload_frame(run, index):
    summary = json.loads((run / "summary.json").read_text())
    check(summary["dll"] == XP2, "unexpected DLL")
    entry = summary["states"][index]
    path = run / entry["file"]
    data = read_save(path)
    check(hashlib.sha256(data).hexdigest() == entry["sha256"], "state digest mismatch")
    with (run / "trace.jsonl").open() as f:
        line = next(line for i, line in enumerate(f) if i == entry["event_index"])
    expected = json.loads(line)["units"]
    BUILD.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=BUILD) as tmp:
        dest = Path(tmp)
        write_save(dest / "six.bin.gz", data)
        speed = summary["header"]["speed"]
        shutil.copyfile(run / "seats.tsv", dest / "seats.tsv")
        if (run / "packs.json").exists():
            shutil.copyfile(run / "packs.json", dest / "packs.json")
        try:
            launch(dest, speed, reload=True)
        except Exception:
            if (dest / "err").exists():
                print((dest / "err").read_text(errors="replace")[-1600:])
            raise
        row = json.loads((dest / "native.jsonl").read_text())
    check(row["kind"] == "reload" and row["turn"] == entry["turn"], "wrong turn")
    check(
        (row["winner"], row["victory"])
        == (
            (summary["winner_team"], summary["victory_index"])
            if entry["terminal"]
            else (-1, -1)
        ),
        "victory changed",
    )
    check(len(expected) == len(row["units"]), "unit count changed")
    for before, after in zip(expected, row["units"], strict=True):
        check(
            all(before[k] == after[k] for k in before.keys() & after.keys()),
            f"{before} != {after}",
        )
    print(
        f"{path.name} reloaded on turn {row['turn']}, {len(expected)} units, winning team {row['winner']}, victory {row['victory']}"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument(
        "frame", type=int, help="zero-based frame number, -1 for the final frame"
    )
    args = parser.parse_args()
    reload_frame(args.run, args.frame)
