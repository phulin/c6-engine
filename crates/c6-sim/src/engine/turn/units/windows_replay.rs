//! Replay selected unit actions using the terrain, city, diplomatic ties,
//! nearby units and player effects observed in the Windows game.
use super::{Simulator, StandingOrder, Unit};
use crate::state::{Board, GameState, Player, PlayerKind};
use crate::{Command, MovementOrder, movement, world};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitKind};
use c6_rules::{
    Age, Dedication, Feature, GreatPersonClass, Terrain, great_people::individuals, stock_rules,
    training::Training,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};

#[derive(Deserialize, Debug, Hash, PartialEq, Eq, Clone)]
struct State {
    #[serde(rename = "type")]
    kind: u8,
    x: i32,
    y: i32,
    damage: i16,
    moves: u32,
    attacks: u8,
    fortify: u8,
    activity: String,
    queue: u32,
    front: i32,
    embarked: u8,
    max_moves: i32,
    max_attacks: i32,
}

#[derive(Clone, Default, Deserialize, Hash, PartialEq, Eq)]
struct Tile {
    terrain: String,
    feature: String,
    #[serde(default)]
    city: bool,
}

#[derive(Deserialize)]
struct Transition {
    event_index: u64,
    owner: u8,
    turn: u32,
    name: String,
    hash: Option<String>,
    unit_key: String,
    tile: Option<Tile>,
    mathematics: bool,
    #[serde(default)]
    nearby_commanders: Vec<String>,
    #[serde(default)]
    bonuses: Vec<String>,
    #[serde(default)]
    parent_actions: Vec<u64>,
    parent_action: Option<u64>,
    before: State,
    after: Option<State>,
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord)]
enum Case {
    RestoreMoves,
    RestoreAttacks,
    FinishMoves,
    Skip,
    Fortify,
    Upkeep,
    ExitFormation,
    TacticalFinish,
}

fn predict(
    case: Case,
    native: &State,
    kind: UnitKind,
    commanders: &[String],
    mathematics: bool,
    tile: &Tile,
    bonuses: &[String],
) -> Result<State, String> {
    let (r, ids) = stock_rules();
    let mut state = GameState::new(
        1,
        1,
        500,
        Board::new(8, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let other = PlayerId::new(1);
    let has = |source: &str| bonuses.iter().any(|k| k == source);
    let foreign = has("subject_land") || has("allied_land") || has("other_land");
    for (idx, home) in [0, 63].into_iter().enumerate() {
        let minor = if idx == 0 {
            case == Case::TacticalFinish
        } else {
            has("subject_land")
        };
        let owner = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            if minor {
                PlayerKind::CityState
            } else {
                PlayerKind::Major
            },
            64,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
        let owns = (owner == other) == foreign;
        let center = owns && tile.city;
        let plot = PlotId::new(if center { 27 } else { home });
        let settler = world::spawn_unit(r, &mut w, owner, ids.settler, plot, None);
        let claim = owns && (has("logistics") || has("future_victory_domination"));
        let lighthouse = owner == actor && has("great_lighthouse");
        if center || claim || lighthouse {
            let city = crate::lifecycle::apply_found_city(
                r,
                ids,
                &mut w,
                owner,
                settler,
                plot,
                String::new(),
            );
            if claim && !center {
                w.claim_plot_for_city(city, PlotId::new(27));
            }
            if lighthouse {
                let kind = r
                    .wonders
                    .iter()
                    .find(|d| d.key == "great_lighthouse")
                    .unwrap()
                    .kind;
                w.complete_wonder(kind, city, PlotId::new(1));
            }
        }
    }
    if has("subject_land") {
        w.add_envoys(actor, other, 3);
    }
    if has("allied_land") {
        use crate::state::diplomacy::{Deal, Terms};
        w.set_met(actor, other);
        w.add_deal(Deal {
            from: actor,
            to: other,
            active: true,
            expires: 20,
            terms: Terms {
                alliance: Some(c6_rules::Alliance::Economic),
                ..Default::default()
            },
        });
    }
    if mathematics {
        w.player_mut(actor).unwrap().insert_tech(ids.mathematics);
    }
    // Radius membership is sufficient here. Place the observed commanders
    // exactly two tiles away and let the simulator check class and era.
    for key in commanders {
        let Some((person, data)) = individuals().find(|(_, d)| d.key == key) else {
            continue;
        };
        let source = match data.class {
            GreatPersonClass::General => ids.great_general,
            GreatPersonClass::Admiral => ids.great_admiral,
            _ => continue,
        };
        let id = world::spawn_unit(r, &mut w, actor, source, PlotId::new(25), None);
        w.edit_great_people(|g| {
            g.past.push(crate::state::great_people::Past {
                person,
                turn: 1,
                cost: 0,
                recipient: Some((actor, id)),
            })
        });
    }
    let terrain = match tile.terrain.trim_end_matches("_HILLS") {
        "TERRAIN_PLAINS" => Terrain::Plains,
        "TERRAIN_DESERT" => Terrain::Desert,
        "TERRAIN_TUNDRA" => Terrain::Tundra,
        "TERRAIN_SNOW" => Terrain::Snow,
        "TERRAIN_COAST" => Terrain::Coast,
        "TERRAIN_OCEAN" => Terrain::Ocean,
        _ => Terrain::Grassland,
    };
    let feature = match tile.feature.as_str() {
        "FEATURE_FOREST" => Feature::Woods,
        "FEATURE_JUNGLE" => Feature::Rainforest,
        "FEATURE_MARSH" => Feature::Marsh,
        "FEATURE_ICE" => Feature::Ice,
        "FEATURE_REEF" => Feature::Reef,
        _ => Feature::None,
    };
    w.set_terrain(PlotId::new(27), terrain, tile.terrain.ends_with("_HILLS"));
    w.set_feature(PlotId::new(27), feature);
    let unit = world::spawn_unit(r, &mut w, actor, kind, PlotId::new(27), None);
    for source in bonuses {
        match source.as_str() {
            "military_organization" | "logistics" | "future_victory_domination" => {
                let policy = r.policies.iter().find(|p| p.key == *source).unwrap();
                w.player_mut(actor)
                    .unwrap()
                    .active_policies_mut()
                    .push(policy.kind);
            }
            "allied_land" | "subject_land" | "other_land" | "great_lighthouse" => {}
            "near_guru" | "near_convoy" => {
                let key = if source == "near_guru" {
                    "guru"
                } else {
                    "supply_convoy"
                };
                let support = r.units.iter().find(|d| d.key == key).unwrap().kind;
                let id = world::spawn_unit(r, &mut w, actor, support, PlotId::new(26), None);
                if source == "near_guru" {
                    w.edit_unit_grants(id, |g| g.training.insert(Training::GuruGuidance));
                }
            }
            "cybernetics" => {
                let tech = r.techs.iter().find(|d| d.key == "cybernetics").unwrap();
                w.player_mut(actor).unwrap().insert_tech(tech.kind);
                crate::traits::grant_researched_promotions(r, &mut w, unit);
            }
            name if name.starts_with("promotion_") => {
                let key = name.strip_prefix("promotion_").unwrap();
                let promotion = r.promotions.iter().find(|d| d.key == key).unwrap();
                w.edit_unit(unit, |u| {
                    u.promotions.insert(promotion.kind.index());
                });
            }
            "guru_guidance" => {
                w.edit_unit_grants(unit, |g| g.training.insert(Training::GuruGuidance))
            }
            "monumentality" | "exodus" => {
                let dedication = if source == "monumentality" {
                    Dedication::Monumentality
                } else {
                    Dedication::ExodusOfTheEvangelists
                };
                let mut player = w.player_mut(actor).unwrap();
                let age = player.ages_mut();
                age.age = Age::Golden;
                age.dedications.insert(dedication as usize);
            }
            _ => panic!("unknown movement source {source}"),
        }
    }
    if case == Case::ExitFormation {
        // Only the departing unit is compared. Give it a passive partner.
        let partner = if r.unit(kind).is_combat() {
            ids.builder
        } else {
            ids.warrior
        };
        let other = world::spawn_unit(r, &mut w, actor, partner, PlotId::new(27), None);
        w.link_escort(unit, other);
    }
    w.edit_unit(unit, |u| {
        if native.activity == "d0aed661" {
            u.standing_order = if native.fortify == Unit::MAX_FORTIFY_TURNS {
                StandingOrder::Fortify
            } else {
                StandingOrder::Sentry
            };
        }
        u.hp = Unit::MAX_HP - native.damage;
        u.movement = MovementPoints::from_q8(native.moves);
        u.attacks_remaining = native.attacks;
        u.fortified_turns = native.fortify;
    });
    let mut sim = Simulator::from_snapshot(state);
    let current = sim.state().units().get(unit).unwrap();
    let allowance = movement::allowance(r, sim.state(), current, current.plot, false);
    let attacks = crate::combat::attacks_per_turn(r, sim.state(), current);
    match case {
        Case::RestoreMoves | Case::RestoreAttacks | Case::Upkeep => sim.restore_unit(unit),
        Case::FinishMoves => movement::finish_unit_moves(
            &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
            unit,
        ),
        Case::TacticalFinish => {
            sim.execute(
                actor,
                Command::Movement(MovementOrder::FinishMoves { unit }),
            )
            .unwrap();
            assert!(sim.state().units().get(unit).unwrap().has_moved);
        }
        Case::Skip | Case::Fortify | Case::ExitFormation => {
            let order = match case {
                Case::ExitFormation => MovementOrder::BreakEscort { unit },
                Case::Skip => MovementOrder::SkipUnit { unit },
                _ => MovementOrder::FortifyUnit { unit },
            };
            sim.execute(actor, Command::Movement(order))
                .map_err(|e| format!("{e:?}"))?;
        }
    }
    let u = sim.state.units().get(unit).unwrap();
    if case == Case::ExitFormation {
        assert!(u.escort.is_none());
    }
    // The simulator refreshes both counters at once. Project only the
    // counter touched by each native call, preserving all unrelated fields.
    assert_eq!(u.plot, PlotId::new(27));
    let mut result = native.clone();
    if case != Case::RestoreMoves {
        result.attacks = u.attacks_remaining;
    }
    if case != Case::RestoreAttacks {
        result.moves = u.movement.q8();
    }
    result.max_moves = (allowance.q8() / 256) as i32;
    result.max_attacks = i32::from(attacks);
    result.damage = Unit::MAX_HP - u.hp;
    result.fortify = u.fortified_turns;
    result.queue = u32::from(u.has_pending_operation());
    result.front = if result.queue == 0 { -1 } else { 12 };
    result.activity = match u.standing_order {
        StandingOrder::None => "6b25012e",
        StandingOrder::Skip | StandingOrder::HeldFortify => "047c048b",
        StandingOrder::Fortify if u.has_pending_operation() => "490cc8e1",
        StandingOrder::Fortify | StandingOrder::Sentry => "d0aed661",
        other => return Err(format!("unexpected activity {other:?}")),
    }
    .into();
    Ok(result)
}

// Report a context difference only if both sides restore to their own
// starting limits and every other field agrees. A missing promotion must
// never hide a different queue, damage, position or activity.
fn allowance_only(case: Case, before: &State, sim: &State, native: &State) -> bool {
    if (sim.max_moves, sim.max_attacks) == (before.max_moves, before.max_attacks) {
        return false;
    }
    let mut projected = sim.clone();
    projected.max_moves = before.max_moves;
    projected.max_attacks = before.max_attacks;
    match case {
        Case::RestoreMoves if sim.moves == sim.max_moves as u32 * 256 => {
            projected.moves = before.max_moves as u32 * 256;
        }
        Case::RestoreAttacks if i32::from(sim.attacks) == sim.max_attacks => {
            projected.attacks = before.max_attacks as u8;
        }
        _ => {}
    }
    projected == *native
}

// Online seed 42, Japan on turn 53. Recruitment at event 205139,
// general at (55,10) at 205206, catapult at (55,12) at 205243.
#[test]
fn newly_recruited_general_affects_same_turn_catapult_upkeep() {
    let before = State {
        kind: 38,
        x: 55,
        y: 12,
        damage: 0,
        moves: 0,
        attacks: 1,
        fortify: 0,
        activity: "6b25012e".into(),
        queue: 0,
        front: -1,
        embarked: 0,
        max_moves: 3,
        max_attacks: 1,
    };
    let catapult = stock_rules()
        .0
        .units
        .iter()
        .find(|d| d.key == "catapult")
        .unwrap()
        .kind;
    let restore = |sources: &[String]| {
        predict(
            Case::RestoreMoves,
            &before,
            catapult,
            sources,
            false,
            &Tile::default(),
            &[],
        )
        .unwrap()
        .moves
    };
    assert_eq!(restore(&[]), 512);
    assert_eq!(restore(&["hannibal_barca".into()]), 768);
}

// Standard seed 42. Both fortify requests were queued immediately.
// The chariot has its full allowance in woods. The horseman received
// an aura after restoration, so four remaining points are below its max.
#[test]
fn fortify_compares_remaining_moves_with_current_tile_and_aura() {
    let ids = stock_rules().1;
    let chariot = State {
        kind: 30,
        x: 48,
        y: 13,
        damage: 27,
        moves: 512,
        attacks: 1,
        fortify: 0,
        activity: "6b25012e".into(),
        queue: 0,
        front: -1,
        embarked: 0,
        max_moves: 2,
        max_attacks: 1,
    };
    let woods = Tile {
        terrain: "TERRAIN_PLAINS".into(),
        feature: "FEATURE_FOREST".into(),
        city: false,
    };
    let a = predict(
        Case::Fortify,
        &chariot,
        ids.heavy_chariot,
        &[],
        true,
        &woods,
        &[],
    )
    .unwrap();
    assert_eq!((a.max_moves, a.fortify, a.front), (2, 1, 12)); // event 580213

    let horseman = State {
        kind: 34,
        x: 25,
        y: 36,
        damage: 66,
        moves: 1024,
        max_moves: 5,
        ..chariot
    };
    let b = predict(
        Case::Fortify,
        &horseman,
        ids.horseman,
        &["hannibal_barca".into()],
        true,
        &Tile::default(),
        &[],
    )
    .unwrap();
    assert_eq!((b.max_moves, b.fortify, b.front), (5, 0, 12)); // event 628181
}

// Online 227602, 296192 and 1194305, Standard 1332882. Explicitly leaving
// a formation places only the issuer again, including on the same tile.
#[test]
fn exit_formation_reapplies_plot_defense_without_restarting_fortify() {
    for (key, native_id, x, y, damage, fortify, activity, moves) in [
        ("roman_legion", 36, 39, 28, 0, 2, "d0aed661", 768),
        ("horseman", 34, 53, 9, 28, 1, "6b25012e", 1024),
        ("cuirassier", 103, 40, 22, 0, 2, "6b25012e", 1024),
        ("cuirassier", 103, 41, 38, 0, 2, "d0aed661", 1024),
    ] {
        let kind = stock_rules()
            .0
            .units
            .iter()
            .find(|d| d.key == key)
            .unwrap()
            .kind;
        let before = State {
            kind: native_id,
            x,
            y,
            damage,
            moves,
            attacks: 1,
            fortify,
            activity: activity.into(),
            queue: 0,
            front: -1,
            embarked: 0,
            max_moves: (moves / 256) as i32,
            max_attacks: 1,
        };
        let result = predict(
            Case::ExitFormation,
            &before,
            kind,
            &[],
            false,
            &Tile::default(),
            &[],
        )
        .unwrap();
        assert_eq!(
            (
                result.fortify,
                result.queue,
                result.activity.as_str(),
                result.moves
            ),
            (0, 0, activity, moves),
            "{key}"
        );
    }
}

// Kabul warrior, Online turn 16, event 35208. FinishMoves updates
// formation movement without waking the sentry or consuming its attack.
#[test]
fn tactical_finish_synchronizes_movement_after_fortify() {
    let before = State {
        kind: 21,
        x: 40,
        y: 5,
        damage: 0,
        moves: 512,
        attacks: 1,
        fortify: 2,
        activity: "d0aed661".into(),
        queue: 0,
        front: -1,
        embarked: 0,
        max_moves: 2,
        max_attacks: 1,
    };
    let result = predict(
        Case::TacticalFinish,
        &before,
        stock_rules().1.warrior,
        &[],
        false,
        &Tile {
            terrain: "TERRAIN_SNOW_HILLS".into(),
            feature: String::new(),
            city: false,
        },
        &[],
    )
    .unwrap();
    assert_eq!(result, State { moves: 0, ..before });
}

#[test]
#[ignore = "requires private Windows XP2 units.jsonl from scripts/native/windows"]
fn replay_windows_units() {
    let path = std::env::var_os("C6_WINDOWS_UNITS").expect("C6_WINDOWS_UNITS");
    let f = std::fs::File::open(path).unwrap();
    let mut totals = BTreeMap::new();
    let mut cache = HashMap::new();
    let mut excluded = 0;
    let mut distinct = BTreeMap::new();
    for line in BufReader::new(f).lines() {
        let t: Transition = serde_json::from_str(&line.unwrap()).unwrap();
        let b = t.before;
        let case = match (t.name.as_str(), t.hash.as_deref()) {
            ("restore_moves", _) => Case::RestoreMoves,
            ("restore_attacks", _) => Case::RestoreAttacks,
            ("finish_moves", _)
                if (6..15).contains(&t.owner)
                    && t.parent_action.is_none()
                    && b.moves > 0
                    && !matches!(t.unit_key.as_str(), "UNIT_TRADER" | "UNIT_SPY") =>
            {
                Case::TacticalFinish
            }
            ("finish_moves", _) => Case::FinishMoves,
            ("unit_command", Some("fcfe4c4d")) => Case::ExitFormation,
            ("unit_operation", Some("2c681908")) => Case::Skip,
            ("unit_operation", Some("d3a6f7e8")) => Case::Fortify,
            _ => continue,
        };
        if b.x < 0
            || b.y < 0
            || (t.owner >= 6 && case != Case::TacticalFinish)
            || (b.activity != "6b25012e"
                && !(matches!(case, Case::ExitFormation | Case::TacticalFinish)
                    && b.activity == "d0aed661"))
            || b.queue != 0
            || b.embarked != 0
            || b.damage >= 100
        {
            excluded += 1;
            continue;
        }
        // The 2024 XP2 collection lacks some DLC rows in our stock catalog.
        let key = t
            .unit_key
            .strip_prefix("UNIT_")
            .unwrap()
            .to_ascii_lowercase();
        let def = stock_rules()
            .0
            .units
            .iter()
            .find(|d| d.key == key)
            .expect("unmapped native unit type");
        // Translate the local scenario to one origin. All local cases must
        // preserve position. Cache by local input, never by the result.
        let mut local = b.clone();
        local.x = 0;
        local.y = 0;
        let tile = t.tile.expect("missing on-map tile");
        let predicted = cache
            .entry((
                case,
                local,
                t.nearby_commanders.clone(),
                t.mathematics,
                tile.clone(),
                t.bonuses.clone(),
            ))
            .or_insert_with(|| {
                predict(
                    case,
                    &b,
                    def.kind,
                    &t.nearby_commanders,
                    t.mathematics,
                    &tile,
                    &t.bonuses,
                )
            });
        if let Ok(s) = predicted {
            s.x = b.x;
            s.y = b.y;
        }
        let counts = totals.entry(case).or_insert([0usize; 4]);
        let expected = t.after.as_ref().expect("unit lost during local order");
        let category = match predicted {
            Ok(s) if s == expected => 0,
            Err(_) if expected == &b => 1,
            Ok(s) if allowance_only(case, &b, s, expected) => 2,
            _ => 3,
        };
        counts[category] += 1;
        if category >= 2 {
            *distinct.entry((case, def.key.as_str())).or_insert(0usize) += 1;
            if counts[category] == 1 || category == 3 && counts[category] <= 5 {
                println!(
                    "{case:?} first difference at turn {} event {} {} before {b:?} expected {expected:?} simulated {predicted:?}",
                    t.turn, t.event_index, def.key
                );
            }
        }
    }
    println!(
        "Windows unit replay [match, unchanged request rejected by sim, different starting allowance, different outcome] {totals:?} excluded {excluded}"
    );
    println!("Differences by type {distinct:?}");
    assert_eq!(totals.len(), 7);
    assert!(
        totals
            .values()
            .all(|counts| counts[2] == 0 && counts[3] == 0)
    );
}

// Compare adjacent serialized states directly. Even with no observed order
// the unit may be displaced, killed, or part of another unit's formation.
// Keep these concrete examples in the report for further investigation.
#[test]
#[ignore = "requires private Windows XP2 turns.jsonl from scripts/native/windows"]
fn replay_windows_frames() {
    let path =
        std::path::PathBuf::from(std::env::var_os("C6_WINDOWS_UNITS").expect("C6_WINDOWS_UNITS"));
    let f = std::fs::File::open(path.with_file_name("turns.jsonl")).unwrap();
    let mut counts = BTreeMap::new();
    let mut cache = HashMap::new();
    for line in BufReader::new(f).lines() {
        let line = line.unwrap();
        if !line.contains("\"name\":\"idle_upkeep\"") {
            continue;
        }
        let mut row: serde_json::Value = serde_json::from_str(&line).unwrap();
        // These fields are available at restore time only. Compare just
        // the shared serialized prefix at the next frame.
        for side in ["before", "after"] {
            if !row[side].is_null() {
                row[side]["max_moves"] = row["max_moves"].clone();
                row[side]["max_attacks"] = row["max_attacks"].clone();
                row[side]["queue"] = 0.into();
                row[side]["front"] = (-1).into();
            }
        }
        let t: Transition = serde_json::from_value(row).unwrap();
        let b = t.before;
        let kind = stock_rules()
            .0
            .units
            .iter()
            .find(|d| {
                d.key
                    .eq_ignore_ascii_case(t.unit_key.strip_prefix("UNIT_").unwrap())
            })
            .unwrap()
            .kind;
        let tile = t.tile.unwrap_or_default();
        let mut local = b.clone();
        local.x = 0;
        local.y = 0;
        let mut predicted = cache
            .entry((
                local,
                t.nearby_commanders.clone(),
                t.mathematics,
                tile.clone(),
                t.bonuses.clone(),
            ))
            .or_insert_with(|| {
                predict(
                    Case::Upkeep,
                    &b,
                    kind,
                    &t.nearby_commanders,
                    t.mathematics,
                    &tile,
                    &t.bonuses,
                )
                .unwrap()
            })
            .clone();
        predicted.x = b.x;
        predicted.y = b.y;
        predicted.max_moves = b.max_moves;
        predicted.max_attacks = b.max_attacks;
        let category = match &t.after {
            None => "removed",
            Some(a) if *a == predicted => "match",
            Some(a) if (a.x, a.y) != (b.x, b.y) && !t.parent_actions.is_empty() => {
                "moved during another order"
            }
            Some(a) if (a.x, a.y) != (b.x, b.y) => "displaced",
            Some(_) => "changed",
        };
        let n = counts.entry(category).or_insert(0usize);
        *n += 1;
        if category != "match" {
            println!(
                "Frame gap {category} turn {} frame {} {} owner {} parents {:?} bonuses {:?}",
                t.turn, t.event_index, t.unit_key, t.owner, t.parent_actions, t.bonuses
            );
        }
        if *n == 1 && category != "match" {
            println!(
                "Frame {category} turn {} event {} {} owner {} before {b:?} expected {:?} simulated {predicted:?}",
                t.turn, t.event_index, t.unit_key, t.owner, t.after
            );
        }
    }
    println!("Windows adjacent frame idle upkeep {counts:?}");
    assert!(counts.contains_key("match"));
}
