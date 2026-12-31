"""Generate and play a Standard game entirely with Windows XP2 under Wine."""

import argparse
import fcntl
import gzip
import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

from content import configure, database_actions
from openings import LEADERS

ROOT = Path(__file__).resolve().parents[3]
RE = ROOT.parent / "c6-re"
BUILD = ROOT / "target/win-xp2"
ASSETS = ROOT.parent / "c6-assets"
XP2 = "324c51e9ea3531758842e16c69e6cddbefbb226c5b675c3d6e60111646c2e98c"


def win(path):
    return "Z:" + str(path.resolve()).replace("/", "\\")


def stage_opening(dest, speed, seed):
    dest.mkdir(parents=True, exist_ok=False)
    # Stage the exact map imports, with the expansion's overrides taking precedence.
    scripts = dest / "scripts"
    scripts.mkdir()
    xp2 = ASSETS / "DLC/Expansion2"
    sources = [xp2 / "Maps/Pangaea.lua", xp2 / "Scripts/WorldCongress.lua"]
    for folder in (ASSETS / "Base/Assets/Maps/Utility", xp2 / "Maps/Utility"):
        sources.extend(p for p in folder.iterdir() if p.suffix.lower() == ".lua")
    files = {}
    for src in sources:
        name = src.stem + ".lua"
        shutil.copyfile(src, scripts / name)
        files[name] = hashlib.sha256(src.read_bytes()).hexdigest()
    actions = database_actions(ASSETS)
    (dest / "packs.json").write_text(json.dumps(actions, indent=2) + "\n")
    slots = [pair.split("/") for pair in LEADERS[seed].split()]
    (dest / "majors.tsv").write_text("".join(
        f"{i}\t{civ}\t{leader}\n" for i, (civ, leader) in enumerate(slots)))
    (dest / "opening.json").write_text(json.dumps(dict(seed=seed, map_seed=seed, speed=speed, scripts=files)) + "\n")


def capture():
    parser = argparse.ArgumentParser()
    parser.add_argument("speed", choices=["standard", "online"])
    parser.add_argument("--seed", type=int, choices=LEADERS, required=True)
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
    stage_opening(dest, args.speed, args.seed)
    launch(dest, args.speed, routes_through=args.routes_through, worker=args.worker)
    opening = dest / "opening.json"
    data = json.loads(opening.read_text())
    data["sha256"] = hashlib.sha256(gzip.decompress((dest / "state-000000.bin.gz").read_bytes())).hexdigest()
    opening.write_text(json.dumps(data, indent=2) + "\n")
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
    inventory = json.loads(manifest.read_text())
    if (dest / "packs.json").exists():
        configure(inventory, json.loads((dest / "packs.json").read_text()))
        manifest.write_text(json.dumps(inventory, indent=2) + "\n")
    config = inventory["configuration"]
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
    if (dest / "packs.json").exists():
        env["C6_BOOTSTRAP_RULES_SNAPSHOT_DIR"] = win(dest)
        env["C6_INSTALLED"] = "1"
    env.pop("C6_ROUTES_ONLY", None)
    env.pop("C6_ROUTES_THROUGH", None)
    if routes_through is not None:
        env["C6_ROUTES_THROUGH"] = str(routes_through)
    env.pop("C6_RELOAD", None)
    if not reload:
        env["C6_NEW_SEED"] = str(json.loads((dest / "opening.json").read_text())["seed"])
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
            cmd, cwd=dest, env=env, stdout=out, stderr=err, timeout=7200, check=True
        )


if __name__ == "__main__":
    capture()
