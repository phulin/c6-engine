"""XP2 opening Duel combat rows, for order_audit --rounds --combat."""
import csv
from itertools import zip_longest
import json
from pathlib import Path
import struct

from map_replay import snapshot_reader


HEADER = ("Game Turn, Attacking Civ, DefendingCiv, AttackerObjType, DefenderObjType, "
          "Attacker Type, Defender Type, AttackerID, DefenderID, AttackerStr, DefenderStr, "
          "AttackerStrMod, DefenderStrMod, AttackerDmg, DefenderDmg").split(", ")


def target_plot(runs, orders, turn, attacker, defender, unit):
    # CombatLog has no coordinates. When the defender acts later, use
    # the previous round's checked snapshot. Earlier majors instead have
    # recorded orders with actual (possibly truncated) move destinations.
    if defender < attacker:
        if defender >= 2:
            raise ValueError("cannot locate an earlier NPC's target from orders")
        for line in reversed(orders):
            if not line.startswith("C6_DUEL_ORDER "):
                continue
            fields = line.split()[1:]
            if (int(fields[1]) // 2 + 1 == turn and int(fields[2]) == defender
                    and fields[3] == "unit" and int(fields[5]) == unit):
                x, y = map(int, fields[10:12] if fields[4] == "move" else fields[6:8])
                return x + 44 * y
        raise ValueError(f"missing turn {turn} order for {defender}/{unit}")
    read = snapshot_reader(runs[turn - 2] if turn > 1 else runs[-1])
    phase = "after" if turn > 1 else "before"
    data = read(f"{phase}-unit-{defender}-{unit}.bin")
    if struct.unpack_from("<II", data) != (28, unit) or struct.unpack_from("<I", data, 40)[0] != defender:
        raise ValueError(f"unexpected unit header for {defender}/{unit}")
    x, y = struct.unpack_from("<ii", data, 28)
    return x + 44 * y


def native(rows, runs, orders):
    # Combat::Manager writes paired types and paired IDs into two columns.
    # The final six columns are bases, modifiers, damage TO each participant.
    if next(rows, None) != HEADER:
        raise ValueError("unsupported CombatLog header")
    for row in rows:
        if len(row) != 13 or row[3] != "1:1":
            raise ValueError(f"expected unit vs unit combat: {row}")
        turn, attacker, defender = map(int, row[:3])
        if not 1 <= turn <= len(runs):
            raise ValueError(f"combat outside replay on turn {turn}")
        a, d = map(int, row[4].split(":"))
        actors = [[owner, unit & 0xffff, row[5+i], int(row[7+i]), int(row[9+i])]
                  for i, (owner, unit) in enumerate(((attacker, a), (defender, d)))]
        yield dict(turn=turn, actors=actors, damage=list(map(int, row[11:])),
                   plot=target_plot(runs, orders, turn, attacker, defender, d))


def compare(reference, replay):
    ok = True
    for expected, actual in zip_longest(reference, replay):
        if expected != actual:
            print(f"combat mismatch native={expected} sim={actual}")
            ok = False
        else:
            print("combat match", actual)
    return ok


def check_combat(runs, lines):
    runtime = json.loads((runs[-1] / "runtime.json").read_text())
    userdata = Path(runtime["execution_paths"]["userdata"])
    path, = userdata.glob("Sid*/Logs/CombatLog.csv")
    replay = (json.loads(line.removeprefix("C6_COMBAT "))
              for line in lines if line.startswith("C6_COMBAT "))
    with path.open(encoding="utf-8-sig", newline="") as log:
        rows = csv.reader(log, skipinitialspace=True)
        return compare(native(rows, runs, runtime["stderr"].splitlines()), replay)
