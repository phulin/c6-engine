"""Compare GOTM 222's reported CO2 to a controlled Coal and Oil model."""

import json
from pathlib import Path
import sys


def candidates(footprint, previous):
    # Standard speed, no carbon capture. XP2 truncates weighted consumption
    # separately by resource before applying PowerProvided * CO2perkWh.
    coal_rate, oil_rate = 4 * 820, 4 * 490
    ceiling = (footprint + 1) * 1000 - 1
    for coal in range(ceiling // coal_rate + 1):
        oil = (ceiling - coal * coal_rate) // oil_rate
        if (coal * coal_rate + oil * oil_rate) // 1000 == footprint and any(
            coal >= c and oil >= o for c, o in previous
        ):
            yield coal, oil


def audit(pair):
    assert pair["seat"]["speed"] == "GAMESPEED_STANDARD"
    assert pair["seat"]["leader"] == "LEADER_SHAKA"
    trained = pair["totals"]["UnitsTrainedByType"]
    print("Trained Artillery and Tanks", trained["UNIT_ARTILLERY"], trained["UNIT_TANK"])
    for plot, tile in enumerate(pair["end"]["plots"]):
        if tile.get("o") == 0 and tile.get("r") in {"RESOURCE_OIL", "RESOURCE_COAL"}:
            site = next((s for s in pair["end"]["sites"] if s["plot"] == plot), {})
            print(plot, tile["r"], tile.get("im"), site.get("type"))
    for city in pair["city_entities"]:
        if city["owner"] == 0:
            if city.get("BuildingsBuiltByType", {}).get("BUILDING_COAL_POWER_PLANT"):
                print("Coal plant", city["plot"])
            for turn, value in city["Production"].items():
                if int(turn) >= 187 and value == 0:
                    print("Zero reported production", city["plot"], turn)
    previous = [(0, 0)]
    print("Turn, CO2, reachable pairs, first and last weighted (Coal, Oil)")
    for sample in pair["turns"]:
        co2 = sample["stats"]["CO2"]
        previous = list(candidates(co2, previous))
        assert previous, sample["turn"]
        if co2:
            print(sample["turn"], co2, len(previous), previous[0], previous[-1])


if __name__ == "__main__":
    audit(json.loads(Path(sys.argv[1]).read_text()))
