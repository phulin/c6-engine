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
    duel = [line for line in output.splitlines() if line.startswith("[Duel Pangaea")]
    oracle, fast = duel
    if "oracle=ON" not in oracle or "fast)" not in fast:
        sys.exit("Expected verified and fast Duel profiles")
    for field in [r"turns=\d+ cmds=\d+", r"victory=.*"]:
        if re.search(field, oracle)[0] != re.search(field, fast)[0]:
            sys.exit("Duel results differ between verified and fast profiles")
    return float(re.search(r"(\d+) turns/s", fast)[1]), float(re.search(r"clone=([\d.]+)", fast)[1])


if __name__ == "__main__":
    binary = build()
    rates, clones = zip(*(measure(binary) for _ in range(7)))
    rate = statistics.median(rates)
    clone = statistics.median(clones)
    print(f"Duel median over seven runs was {rate} turns/s with {clone} µs clones")
    if rate <= 5000 or clone >= 15:
        sys.exit("Duel must exceed 5000 turns/s and clone in under 15 µs")
