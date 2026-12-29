"""Run a complete game from a pinned seed-42 opening with the Windows XP2 DLL."""

import argparse
import fcntl
import gzip
import hashlib
import json
import os
import shutil
import struct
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


OPENINGS = {
    "online": (
        "native-detail",
        "73d9a1e44fe2bf77bf28ecff6cebfc236f48db2ddf42389225ac36ff6c61250b",
    ),
    "standard": (
        "reference",
        "0efc2b96eedbd0c14ef0e9a1e1798524ede4091d51a326f007aa6f67dce895b1",
    ),
}


def opening_data(speed, seed):
    """Keep the pinned map and pre-move state, vary the gameplay stream."""
    if not 0 <= seed <= 0xFFFFFFFF:
        raise ValueError("seed must fit in 32 bits")
    directory, sha = OPENINGS[speed]
    opening = (
        ROOT.parent / "c6-six-ai/artifacts" / directory / "seed-42/state-000000.bin.gz"
    )
    data = gzip.decompress(opening.read_bytes())
    if hashlib.sha256(data).hexdigest() != sha:
        raise ValueError(f"Unexpected opening state in {opening}")
    if seed == 42:
        return data
    if speed != "standard":
        raise ValueError("alternate seeds require Standard speed")
    # XP2 serializes the current random state and its draw count. Keep
    # the count from the opening so the first decision uses draw 2304.
    marker = struct.pack("<III", 1, 2020680725, 2303)
    if data.count(marker) != 1:
        raise ValueError("expected the Standard gameplay generator")
    current = seed
    for _ in range(2303):
        current = (1103515245 * current + 12345) & 0xFFFFFFFF
    return data.replace(marker, struct.pack("<III", 1, current, 2303))


def capture():
    parser = argparse.ArgumentParser()
    parser.add_argument("speed", choices=OPENINGS)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--routes-through",
        type=int,
        help="record routes and stop after this turn for diagnosis",
    )
    parser.add_argument(
        "--seed", type=int, default=42, help="gameplay seed on the pinned map"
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
    data = opening_data(args.speed, args.seed)
    dest = args.output.resolve()
    dest.mkdir(parents=True, exist_ok=False)
    write_save(dest / "six.bin.gz", data)
    (dest / "seed.txt").write_text(f"{args.seed}\n")
    launch(dest, args.speed, routes_through=args.routes_through, worker=args.worker)
    if args.routes_through is not None:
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
