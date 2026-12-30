"""Run the release example sequentially and check median Duel performance."""

import json
import re
import statistics
import subprocess
import sys


def build():
    command = [
        "cargo", "build", "--release", "--locked", "-p", "c6-ai",
        "--example", "self_play", "--message-format=json",
    ]
    output = subprocess.check_output(command, text=True)
    for line in output.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == "self_play":
            return message["executable"]
    sys.exit("Cargo did not produce the self_play example")


def measure(binary):
    output = subprocess.check_output([binary], text=True)
    print(output, end="")
    duel = re.search(r"^\[Duel Pangaea [^\n]*?\((\d+) turns/s, .*?clone=([\d.]+)µs", output, re.M)
    if not duel:
        sys.exit("Missing Duel Pangaea throughput or clone time")
    return float(duel[1]), float(duel[2])


if __name__ == "__main__":
    binary = build()
    rates, clones = zip(*(measure(binary) for _ in range(7)))
    rate = statistics.median(rates)
    clone = statistics.median(clones)
    print(f"Duel median over seven runs was {rate} turns/s with {clone} µs clones")
    if rate <= 5000 or clone >= 15:
        sys.exit("Duel must exceed 5000 turns/s and clone in under 15 µs")
