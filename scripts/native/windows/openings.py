"""Generate fresh Standard turn-one streams with the sibling Linux XP2 harness."""

import argparse
import shutil
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

from capture import RE, ROOT, native_seats

# The base + XP2 installation has 29 playable leaders. Exercise all of them.
LEADERS = {
    47: "BARBAROSSA CLEOPATRA GANDHI PERICLES PETER_GREAT VICTORIA",
    48: "CATHERINE_DE_MEDICI SALADIN GILGAMESH HARDRADA MVEMBA PHILIP_II",
    49: "DIDO KRISTINA MANSA_MUSA MATTHIAS_CORVINUS PACHACUTI SULEIMAN",
    50: "LAURIER ELEANOR_FRANCE GORGO HOJO KUPE PEDRO",
    51: "ELEANOR_ENGLAND QIN T_ROOSEVELT TOMYRIS TRAJAN BARBAROSSA",
}


def generate(dest, first):
    if dest.exists():
        raise FileExistsError(dest)
    with sqlite3.connect(f"file:{RE}/artifacts/rules/run-1/gameplay.sqlite?mode=ro", uri=True) as db:
        civ = {leader.removeprefix("LEADER_"): name.removeprefix("CIVILIZATION_")
               for leader, name in db.execute("SELECT LeaderType, CivilizationType FROM CivilizationLeaders")}
    rosters = {seed: [(civ[key], key) for key in row.split()] for seed, row in LEADERS.items()}
    # The harness pins fixture sources to its own HEAD before building.
    # Stage only the slot choices in a private clone beside its dependencies.
    with tempfile.TemporaryDirectory(dir=ROOT.parent, prefix="xp2-openings-") as tmp:
        subprocess.run(["git", "clone", "-q", ROOT.parent / "c6-six-ai", tmp], check=True)
        config = Path(tmp) / "tools/scenario_configuration.py"
        text = config.read_text()
        start = text.index("    pairs = [", text.index("def six_ai_fixture("))
        end = text.index("    slots = ", start)
        # Validate the selected pairs against both of the loaded player
        # catalogs and include the expansion XML in the fixture digest.
        patch = """    profile = _once(profile, '    players=ET.parse(assets/paths[2]).getroot()',
        "    paths.append('DLC/expansion2/config/expansion2_players.xml')\\n"
        "    players=ET.parse(assets/paths[2]).getroot()\\n"
        "    players.append(ET.parse(assets/paths[-1]).getroot())")
"""
        config.write_text(text[:start] + f"    pairs = {rosters!r}[seed]\n" + patch + text[end:])
        cache = ROOT.parent / "c6-six-ai/target/build-tools"
        if (cache / "ccache/usr/bin/ccache").is_file():
            (Path(tmp) / "target").mkdir(exist_ok=True)
            (Path(tmp) / "target/build-tools").symlink_to(cache, target_is_directory=True)
        subprocess.run(["git", "commit", "-qm", "Select native XP2 opening rosters", "--",
                        "tools/scenario_configuration.py"], cwd=tmp, check=True)
        result = subprocess.run([sys.executable, "tools/six_ai.py", "--seed", str(first),
                        "--games", str(max(rosters) - first + 1), "--turns", "1", "--output", "artifacts/batch"],
                       cwd=tmp, check=False)
        shutil.move(Path(tmp) / "artifacts/batch", dest)
        result.check_returncode()
        for seed in range(first, max(rosters) + 1):
            seats = native_seats(dest / f"seed-{seed}").splitlines()
            if [tuple(s.split()[1:]) for s in seats[:6]] != rosters[seed]:
                raise ValueError(f"wrong native roster for seed {seed}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--first", type=int, choices=LEADERS, default=min(LEADERS))
    args = parser.parse_args()
    generate(args.output, args.first)
