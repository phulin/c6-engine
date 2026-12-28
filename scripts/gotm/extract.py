"""Emit the CIVVIS reader's validated replay.prepare pair as JSON on stdout."""

import argparse
import json
from pathlib import Path
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True, help="trusted CIVVIS checkout")
    parser.add_argument("--start", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    from replay import load, prepare, vocabulary

    types = vocabulary(args.reader)
    finish = load(args.finish, types)
    pair = prepare(load(args.start, types), finish)
    pair["conquests"] = finish[1]["stats"].get("CitiesConquered", {})
    json.dump(pair, sys.stdout, separators=(",", ":"))
    print()


if __name__ == "__main__":
    main()
