"""Emit the CIVVIS reader's validated save pair as JSON on stdout."""

import argparse
import json
from pathlib import Path
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True, help="trusted CIVVIS checkout")
    parser.add_argument("--archive", type=Path, help="trusted CIVVIS checkout with tools/gotm_archive")
    parser.add_argument("--start", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    from replay import load, prepare, vocabulary

    if args.archive:
        sys.path.insert(0, str(args.archive.resolve() / "tools/gotm_archive"))
        import save
        from intervals import city_entities, prepare
        from plots import identify_lakes, read_map
        from replay import neighbors
        from series import history

        def load(path, types):
            core, seat = save.game_core(path)
            board = read_map(core, types)
            identify_lakes(board, neighbors)
            return seat, dict(history(core, save), entities=city_entities(core)), board

    types = vocabulary(args.reader)
    finish = load(args.finish, types)
    opening = load(args.start, types)
    pair = prepare(opening, finish)
    pair["opening_totals"] = opening[1]["totals"]
    pair["conquests"] = finish[1]["stats"].get("CitiesConquered", {})
    pair["totals"] = finish[1]["totals"]
    json.dump(pair, sys.stdout, separators=(",", ":"))
    print()


if __name__ == "__main__":
    main()
