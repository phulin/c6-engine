"""Run a complete game from a native turn-one opening with the Windows XP2 DLL."""

import argparse
import fcntl
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

from saves import write_save

ROOT = Path(__file__).resolve().parents[3]
RE = ROOT.parent / "c6-re"
BUILD = ROOT / "target/win-xp2"
ASSETS = ROOT.parent / "c6-assets"
XP2 = "324c51e9ea3531758842e16c69e6cddbefbb226c5b675c3d6e60111646c2e98c"


def win(path):
    return "Z:" + str(path.resolve()).replace("/", "\\")


ONLINE = ROOT.parent / "c6-six-ai/artifacts/native-detail/seed-42"


def native_seats(source):
    # Use the resolved slots after native city-state selection, including
    # replacements whose internal identifiers differ from displayed names.
    log = (source / "logs/GameCore.log").read_text()
    slots = {
        int(owner): (civ, leader or civ)
        for owner, civ, leader in re.findall(
            r"Player (\d+): Civilization - CIVILIZATION_(\w+) \(-?\d+\) +Leader - (?:LEADER_(\w+)|\(null\))",
            log,
        )
    }
    if sorted(slots) != [*range(15), 62, 63] or len({slots[i][0] for i in range(6)}) != 6:
        raise ValueError("incomplete native roster")
    return "".join(f"{i}\t{civ}\t{leader}\n" for i, (civ, leader) in sorted(slots.items()))


def stage_opening(dest, speed, source):
    with (source / "turns.jsonl").open() as f:
        first = json.loads(next(f))
    frame = json.loads((source / "capture.json").read_text())["states"][0]
    data = gzip.decompress((source / frame["file"]).read_bytes())
    if first["turn"] != 1 or frame["turn"] != 1 or hashlib.sha256(data).hexdigest() != frame["sha256"]:
        raise ValueError("wrong native opening")
    seats = native_seats(source)
    dest.mkdir(parents=True, exist_ok=False)
    write_save(dest / "six.bin.gz", data)
    (dest / "seats.tsv").write_text(seats)
    manifest = {
        "map_seed": first["map_seed_input"],
        "seed": first["sync_seed_input"],
        "speed": speed,
        "sha256": frame["sha256"],
    }
    (dest / "opening.json").write_text(json.dumps(manifest) + "\n")


def capture():
    parser = argparse.ArgumentParser()
    parser.add_argument("speed", choices=["standard", "online"])
    parser.add_argument("--opening", type=Path, help="native opening directory")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--routes-through",
        type=int,
        help="record routes and stop after this turn for diagnosis",
    )
    parser.add_argument(
        "--worker",
        type=int,
        choices=range(1, 6),
        help="use an isolated build and Wine prefix",
    )
    args = parser.parse_args()
    if args.routes_through is not None and not 1 <= args.routes_through <= 500:
        parser.error("expected a turn from 1 to 500")
    dest = args.output.resolve()
    if args.speed == "standard" and args.opening is None:
        parser.error("Standard requires --opening from openings.py")
    stage_opening(dest, args.speed, args.opening or ONLINE)
    launch(dest, args.speed, routes_through=args.routes_through, worker=args.worker)
    if args.routes_through is not None and args.routes_through < 500:
        return
    subprocess.run(
        [sys.executable, "-B", Path(__file__).with_name("audit.py"), dest], check=True
    )


def launch(dest, speed, reload=False, routes_through=None, worker=None):
    # Inventory reads the installation. The host writes only to its own
    # build, Wine prefix and recording. Exclude tools that modify shared
    # assets, and serialize writers within each worktree and worker.
    build = BUILD if worker is None else BUILD / f"worker-{worker}"
    build.mkdir(parents=True, exist_ok=True)
    with (
        (RE / "target/linux/mod-activation/probe.lock").open("r") as assets,
        (build / "capture.lock").open("a") as local,
    ):
        fcntl.flock(local, fcntl.LOCK_EX)
        fcntl.flock(assets, fcntl.LOCK_SH)
        run_host(dest, speed, reload, routes_through, build)


def run_host(dest, speed, reload, routes_through, build):
    subprocess.run(
        [
            "make",
            "-s",
            "-j4",
            "-f",
            "scripts/native/windows/Makefile",
            f"OUT={build.relative_to(ROOT)}",
        ],
        cwd=ROOT,
        check=True,
    )
    manifest = dest / "inputs.json"
    subprocess.run(
        [
            sys.executable,
            RE / "tools/bootstrap/run.py",
            "--content-recipe",
            "xp2",
            "--startup-game",
            "--inventory-only",
            "--output",
            manifest,
        ],
        check=True,
    )
    config = json.loads(manifest.read_text())["configuration"]
    if config["target_sha256"] != XP2:
        raise ValueError("unsupported DLL")
    for runtime in config["runtime_providers"]:
        shutil.copyfile(ASSETS / runtime, build / Path(runtime).name)
    loc = build / "localization.tsv"
    loc.write_text(
        "".join(
            f"{Path(s['path']).suffix[1:]}\t{s['sha256']}\t{win(ASSETS / s['path'])}\n"
            for s in config["localization"]["sources"]
        )
    )
    content = build / "content.tsv"
    content.write_text(
        "".join(
            "\t".join(
                [s[k] for k in ("database", "format", "phase", "sha256")]
                + [win(ASSETS / s["path"])]
                + ([s["action_id"]] if s.get("action_id") else [])
            )
            + "\n"
            for s in config["content_recipe"]["steps"]
        )
    )
    env = dict(
        os.environ,
        C6_SPEED=speed,
        WINEPREFIX=str(build / "prefix"),
        WINEARCH="win64",
        WINEDEBUG="-all",
        WINEDLLOVERRIDES="msvcp140,vcruntime140,ucrtbase=n",
        C6_BOOTSTRAP_LOCALIZATION_MANIFEST=win(loc),
        C6_BOOTSTRAP_ICU_PATH=win(ASSETS / "Base/Assets/Text/icudt56l.dat"),
    )
    env.pop("C6_ROUTES_ONLY", None)
    env.pop("C6_ROUTES_THROUGH", None)
    if routes_through is not None:
        env["C6_ROUTES_THROUGH"] = str(routes_through)
    env.pop("C6_RELOAD", None)
    if reload:
        env["C6_RELOAD"] = "1"
    wine = shutil.which("wine64") or "/usr/lib/wine/wine64"
    if not (build / "prefix/drive_c/windows/system32/kernel32.dll").exists():
        subprocess.run(
            [wine, "wineboot.exe", "-i"],
            env=dict(env, WINEDLLOVERRIDES=""),
            check=True,
            timeout=120,
        )
    deps = ASSETS / "Base/Binaries/Win64Steam"
    cmd = [
        wine,
        build / "host.exe",
        win(ASSETS / config["dependencies"][0]["path"]),
        win(deps),
        win(deps / "CivilizationVI.exe"),
        "--xp2-content-load",
        win(content),
        win(dest / "six.bin.gz"),
    ]
    with (dest / "out").open("w") as out, (dest / "err").open("w") as err:
        subprocess.run(
            cmd, cwd=dest, env=env, stdout=out, stderr=err, timeout=3600, check=True
        )


if __name__ == "__main__":
    capture()
