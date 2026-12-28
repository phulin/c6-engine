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


# Types.Hash for DISTRICT_CITY_CENTER in the installed XP2 rules.
CENTER = bytes.fromhex("7d00328a")


def centers(read, owner):
    # Player snapshots contain City::Instance v51 and District::Instance
    # v15. Check both records by full local city ID and location. CombatLog
    # identifies the defending district, whose slot can differ from the city.
    data = read(f"after-player-{owner}-0.bin")
    sites = {}
    pos = data.find(CENTER, 20)
    while pos >= 0:
        version, district, x, y, city = struct.unpack_from("<IIiiI", data, pos-20)
        if version == 15:
            if (pos+16 > len(data) or not 0 <= x < 44 or not 0 <= y < 26 or district in sites
                    or data.count(struct.pack("<4I", 51, city, x, y)) != 1):
                raise ValueError(f"invalid center for {owner}/{district}")
            damage, outer, last = struct.unpack_from("<3i", data, pos+4)
            sites[district] = [owner, district & 0xffff, x + 44*y, damage, outer,
                               None if last == -100 else last]
        pos = data.find(CENTER, pos+4)
    return sites


def check_centers(runs, lines):
    frames = (json.loads(line.removeprefix("C6_AUDIT "))
              for line in lines if line.startswith("C6_AUDIT "))
    rounds = (f for f in frames if f["phase"].startswith("round "))
    ok = True
    for turn, run in enumerate(runs, 1):
        frame = next(rounds, None)
        if not frame or frame["phase"] != f"round {turn}":
            raise ValueError(f"missing combat boundary for round {turn}")
        read = snapshot_reader(run)
        expected = sorted(site for owner in range(4) for site in centers(read, owner).values())
        if frame.get("centers") != expected:
            print(f"round {turn} center damage mismatch native={expected} sim={frame.get('centers')}")
            ok = False
    return ok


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
        if len(row) != 13 or row[3] not in ("1:1", "1:3"):
            raise ValueError(f"expected unit vs unit or city-center combat: {row}")
        turn, attacker, defender = map(int, row[:3])
        if not 1 <= turn <= len(runs):
            raise ValueError(f"combat outside replay on turn {turn}")
        a, d = map(int, row[4].split(":"))
        actors = [[owner, unit & 0xffff, row[5+i], int(row[7+i]), int(row[9+i])]
                  for i, (owner, unit) in enumerate(((attacker, a), (defender, d)))]
        if row[3] == "1:3":
            site = centers(snapshot_reader(runs[turn-1]), defender).get(d)
            if site is None:
                raise ValueError(f"missing surviving city center for {defender}/{d}")
            plot = site[2]
        else:
            plot = target_plot(runs, orders, turn, attacker, defender, d)
        yield dict(turn=turn, actors=actors, damage=list(map(int, row[11:])), plot=plot)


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
        ok = compare(native(rows, runs, runtime["stderr"].splitlines()), replay)
    return check_centers(runs, lines) and ok
