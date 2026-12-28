"""Read XP2's past Great People timeline, including passes with no recipient."""

import argparse
from pathlib import Path
import re
import struct
import sys


def timeline(core, save):
    """Return (turn, claimant seat, simulator key, offer cost) in save order."""
    definitions = Path(__file__).resolve().parents[2] / "crates/c6-rules/src/great_people.rs"
    people = {}
    for key, role, era in re.findall(r'\("([a-z0-9_]+)",\s*(\w+),\s*(\w+),', definitions.read_text()):
        person = save.type_id("GREAT_PERSON_INDIVIDUAL_" + key.upper())
        people[person] = (key, save.type_id("GREAT_PERSON_CLASS_" + role.upper()),
                          save.type_id("ERA_" + era.upper()))

    entry = struct.Struct("<IIIIiii")
    marker = struct.pack("<I", 5)
    candidates = []
    for match in re.finditer(re.escape(marker), core):
        start = match.start()
        if start < 4 or start + entry.size > len(core):
            continue
        n, = struct.unpack_from("<I", core, start - 4)
        if not 1 <= n <= len(people) or start + n * entry.size > len(core):
            continue
        # A preceding entry ends in a turn which can look like a count.
        if start >= entry.size and core[start-entry.size:start-entry.size+4] == marker:
            continue
        end = start + n * entry.size
        if core[end:end + 4] == marker:
            continue
        rows = []
        seen = set()
        for offset in range(start, start + n * entry.size, entry.size):
            version, person, role, era, cost, seat, turn = entry.unpack_from(core, offset)
            if (version != 5 or person in seen or person not in people
                    or people[person][1:] != (role, era) or cost < 0 or turn < 0
                    or (rows and turn < rows[-1][0])):
                break
            seen.add(person)
            rows.append((turn, seat, people[person][0], cost))
        else:
            candidates.append(rows)
    save.require(len(candidates) == 1, f"expected one past Great People timeline, found {len(candidates)}")
    return candidates[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    core, _ = save.game_core(args.finish)
    print("turn seat individual cost")
    for row in timeline(core, save):
        print(*row)


if __name__ == "__main__":
    main()
