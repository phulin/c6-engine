# Game of the Month save pairs

Use Python 3.10+ with a trusted CIVVIS checkout containing
`tools/gotm/{save,replay}.py` and the corresponding vocabulary. The entrypoint
imports that checkout's Python code. It runs the reader's join checks, emits
the prepared pair as JSON and adds `conquests`, the local player's recorded
`CitiesConquered` counts keyed by turn. Keep the saves and JSON outside Git.

## GOTM 222

Set `CIVVIS` to the reader checkout and `SAVES` to the archive directory.

```sh
pair=$(mktemp)
python3 scripts/gotm/extract.py --reader "$CIVVIS" \
  --start "$SAVES/776661.Civ6Save" --finish "$SAVES/777255.Civ6Save" > "$pair" &&
C6_GOTM_222="$pair" cargo test -p c6-sim --lib gotm_222_first_conquest -- --ignored --nocapture
```

The first conquest on turn 167 coincides with one acquired city at plot 1084
(48, 14). Its population is five in the next summary. The test uses the saved
map dimensions, wrapping, center terrain and feature, turn and leader to
exercise the simulator's city transfer and garrison loyalty functions.

The reader has no ordered combat log. The test supplies a seven-population
defender, a single Warrior with Mercenaries unlocked and an otherwise empty
grassland board. The expected Corps promotion and two additional loyalty
points follow XP2's Isibongo rules. These are controlled inputs and rule
checks. The saved history cannot establish the actual unit, civic unlocks,
pre-capture population or resulting loyalty.

Run the same pair with `C6_GOTM_222="$pair" cargo test -p c6-sim --lib gotm_222_ikanda_building_lines -- --ignored` to check the five completed Ikandas
in founded cities. Their building records include three Stable, Armory and
Military Academy sets and one Barracks. The test recreates these sets in
controlled cities and checks the Zulu bonus of 20 Gold and 10 Science in
total if all ten buildings operate. The records do not establish pillage
status or final city yields.
