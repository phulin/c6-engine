//! Replay edge-local XP2 movement facts. No external map or save is required.
//! Set CIVVIS_ISOLATED_MOVEMENT to the original JSONL to verify the transcript
//! and feed the actual isolated observations through the same command path.
use super::*;
use crate::SimRuntime;
use crate::movement::search::MovementPolicy as Policy;
use crate::state::{Board, PlayerKind};
use crate::{Command, MovementOrder, Simulator, world::spawn_unit};
use c6_core::{Direction, MovementPoints as Mp, UnitKind};
use c6_core::{DistrictKind, GovernmentKind, TechKind};
use c6_rules::{Feature, GameSpeed, Terrain, stock_rules};
use serde_json::Value;

type Hex = (u16, u16);
type Tile = (Terrain, bool, Feature, u8);
type Probe = (UnitKind, Hex, Hex, Tile, Tile, u32, u32);

fn replay(turn: u32, (kind, from, to, a, b, start, end): Probe, bonus: i32) {
    let r = stock_rules();
    let mut s = GameState::new(
        Board::new(74, 46, true, Terrain::Grassland),
        crate::GameSettings {
            turn_limit: 250,
            content: r.content,
            speed: GameSpeed::Online,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = PlayerId::new(0);
    for _ in 0..2 {
        w.add_player(String::new(), PlayerKind::Major, GovernmentKind::Chiefdom);
    }
    w.set_turn(turn);
    let mut set = |(x, y): Hex, (terrain, hills, feature, rivers): Tile| {
        let p = w.state().board().geometry().plot_at(x, y).unwrap();
        w.set_terrain(p, terrain, hills);
        w.set_feature(p, feature);
        for d in Direction::ALL {
            if rivers & d.bit() != 0 {
                w.set_river(p, d);
            }
        }
        p
    };
    let from = set(from, a);
    let to = set(to, b);
    if a.0.is_water() || b.0.is_water() {
        w.grant_tech(actor, TechKind::Shipbuilding);
    }
    // The isolated run starts with a Settler and has its capital here
    // from turn two. In particular, probe four departs a city.
    let home = w.state().board().geometry().plot_at(52, 9).unwrap();
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, home, None);
    if (2..=10).contains(&turn) {
        crate::lifecycle::apply_found_city(&mut w, actor, settler, home, String::new());
    }
    let id = spawn_unit(&mut w, actor, kind, from, None);
    // Model the recorded +1 all-domain allowance as a direct movement
    // modifier, without importing the rest of Gran Colombia's trait.
    if bonus != 0 {
        w.set_unit_sea_movement(id, bonus);
    }
    w.set_unit_embarked(id, a.0.is_water());
    w.set_unit_movement(id, Mp::from_whole(start));
    w.set_unit_movement_start(id, w.unit(id).movement);
    assert_eq!(max_movement(w.state(), id), Mp::from_whole(start));
    crate::visibility::refresh_all(&mut w);
    let at = tactical_reach(&s, &mut SimRuntime::rebuild(&s), id, NavView::Actual, 1)
        .iter()
        .copied()
        .find(|p| p.plot == to)
        .unwrap();
    assert_eq!(at.unit_remaining, Some(Mp::from_whole(end)), "turn {turn}");
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(
        actor,
        Command::Movement(MovementOrder::MoveUnit { unit: id, to }),
    )
    .unwrap();
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(
        (u.plot, u.movement, u.embarked),
        (to, Mp::from_whole(end), b.0.is_water()),
        "turn {turn}"
    );
    if b.0.is_water() {
        assert_eq!(max_movement(sim.state(), id), Mp::from_whole(3));
    }
}

#[test]
fn isolated_movement_20260910() {
    // CIVVIS/data/fixtures/player_transfer/isolated_movement_20260910.jsonl
    // transfer-3386-isolated-20260910, consecutive settled sequences 1..10.
    use Feature::{Floodplains, None, Woods};
    use Terrain::*;
    let g = (Grassland, false, None, 0);
    let gh = (Grassland, true, None, 0);
    let d = (Desert, false, None, 0);
    let dh = (Desert, true, None, 0);
    let df = (Desert, false, Floodplains, 33);
    let pf = (Plains, false, Floodplains, 61);
    let probes = [
        (UnitKind::Warrior, (51, 9), (52, 10), g, gh, 2, 0),
        (UnitKind::Warrior, (52, 10), (52, 11), gh, dh, 2, 0),
        (UnitKind::Warrior, (52, 11), (53, 12), dh, d, 2, 1),
        (
            UnitKind::Scout,
            (52, 9),
            (53, 10),
            (Grassland, true, None, 2),
            g,
            3,
            2,
        ),
        (UnitKind::Scout, (52, 11), (53, 12), dh, d, 3, 2),
        (
            UnitKind::Scout,
            (52, 13),
            (53, 14),
            dh,
            (Grassland, false, Woods, 0),
            3,
            1,
        ),
        (UnitKind::Scout, (52, 15), (53, 16), d, d, 3, 2),
        (UnitKind::Scout, (53, 16), (53, 17), d, df, 3, 2),
        (UnitKind::Scout, (53, 17), (54, 18), df, pf, 3, 0),
        (
            UnitKind::Scout,
            (54, 18),
            (54, 19),
            pf,
            (Plains, false, Floodplains, 4),
            3,
            0,
        ),
    ];
    let input = std::env::var_os("CIVVIS_ISOLATED_MOVEMENT")
        .map(|path| read_probes(&std::fs::read_to_string(path).unwrap()));
    if let Some(rows) = &input {
        assert_eq!(rows, &probes);
    }
    for (n, probe) in input.as_deref().unwrap_or(&probes).iter().enumerate() {
        replay(n as u32 + 1, *probe, 0);
    }
}

// As in CIVVIS live_divergence/action_replay, freeze the preceding tiles
// at begin, then pair same-frame observations by the issued unit's ID.
fn read_probes(text: &str) -> Vec<Probe> {
    let xy = |v: &Value| {
        (
            v["x"].as_u64().unwrap() as u16,
            v["y"].as_u64().unwrap() as u16,
        )
    };
    let mut tiles = std::collections::HashMap::new();
    let mut rows = Vec::new();
    let mut events = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    while let Some(e) = events.next() {
        match e["kind"].as_str().unwrap() {
            "seat" => assert_eq!(e["ruleset"], "RULESET_EXPANSION_2"),
            "tiles" => {
                assert!(e["turn"].as_u64().unwrap() <= rows.len() as u64 + 1);
                for p in e["plots"].as_array().unwrap() {
                    tiles.insert(xy(p), p.clone());
                }
            }
            "action_transition_begin" => {
                let order = &e["order"];
                assert_eq!(order["verb"], "MOVE_TO");
                assert_eq!(e["sequence"], rows.len() + 1);
                assert_eq!(e["turn"], e["sequence"]);
                assert_eq!(e["isolated"], true);
                let mut read = |kind: &str| {
                    let event = events.next().unwrap();
                    assert_eq!(event["kind"], kind);
                    for key in ["turn", "frame", "run"] {
                        assert_eq!(event[key], e[key]);
                    }
                    event
                };
                let mut unit = |kind: &str| {
                    read(kind)["units"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|u| u["id"] == order["subject"])
                        .unwrap()
                        .clone()
                };
                let before = unit("action_transition_before");
                let after = unit("action_transition_after");
                let end = read("action_transition_end");
                assert_eq!(end["sequence"], e["sequence"]);
                assert_eq!(end["phase"], "settled");
                assert_eq!(end["accepted"], true);
                assert_eq!(end["threw"], false);
                assert_eq!(xy(&after), xy(order));
                let tile = |at| {
                    let p = &tiles[&at];
                    let t = p["t"].as_str().unwrap();
                    let terrain = match t.trim_end_matches("_HILLS") {
                        "TERRAIN_DESERT" => Terrain::Desert,
                        "TERRAIN_GRASS" => Terrain::Grassland,
                        "TERRAIN_PLAINS" => Terrain::Plains,
                        _ => panic!("unsupported terrain {t}"),
                    };
                    let feature = match p["f"].as_str() {
                        Some("FEATURE_FOREST") => Feature::Woods,
                        Some("FEATURE_FLOODPLAINS" | "FEATURE_FLOODPLAINS_PLAINS") => {
                            Feature::Floodplains
                        }
                        None => Feature::None,
                        Some(f) => panic!("unsupported feature {f}"),
                    };
                    (
                        terrain,
                        t.ends_with("_HILLS"),
                        feature,
                        p["rv"].as_u64().unwrap() as u8,
                    )
                };
                let kind = match before["kind"].as_str().unwrap() {
                    "UNIT_WARRIOR" => UnitKind::Warrior,
                    "UNIT_SCOUT" => UnitKind::Scout,
                    k => panic!("unsupported unit {k}"),
                };
                let moves = |v: &Value| v["moves"].as_u64().unwrap() as u32;
                rows.push((
                    kind,
                    xy(&before),
                    xy(order),
                    tile(xy(&before)),
                    tile(xy(order)),
                    moves(&before),
                    moves(&after),
                ));
            }
            "fixture_provenance" => (),
            k => panic!("unexpected event {k}"),
        }
    }
    rows
}

#[test]
fn scout_and_horseman_lose_excess_movement_before_paying_for_embarkation() {
    // CIVVIS/docs/eval/2026-10-26-released-queue-keeps-paid-work/native-events.jsonl.gz
    // civvis-20261026T021028Z, frames 0 -> 1, each with one host_move for
    // the subject. The archer already at sea pays one to enter a reef.
    let coast = (Terrain::Coast, false, Feature::None, 0);
    let reef = (Terrain::Coast, false, Feature::Reef, 0);
    let jungle = (Terrain::Plains, false, Feature::Rainforest, 0);
    let plain = (Terrain::Plains, false, Feature::None, 0);
    replay(
        53,
        (UnitKind::Scout, (28, 21), (29, 21), jungle, coast, 4, 0),
        1,
    ); // 196608
    replay(
        68,
        (UnitKind::Archer, (9, 14), (8, 14), coast, reef, 3, 2),
        1,
    ); // 1048585
    replay(
        139,
        (UnitKind::Horseman, (13, 16), (12, 16), plain, reef, 5, 0),
        1,
    ); // 3080197
}

// Windows 54, 1193462. Logistics expires on landing outside the border.
#[test]
fn landing_cap_checks_logistics_at_the_destination() {
    let actor = PlayerId::new(0);
    let [home, sea, land] = [49, 51, 52].map(PlotId::new);
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_terrain(sea, Terrain::Coast, false);
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, home, None);
    let city = crate::lifecycle::apply_found_city(&mut w, actor, settler, home, String::new());
    w.claim_plot_for_city(city, sea);
    w.add_active_policy(actor, c6_core::PolicyKind::Logistics);
    w.grant_tech(actor, TechKind::Shipbuilding);
    let id = spawn_unit(&mut w, actor, UnitKind::LineInfantry, sea, None);
    w.set_unit_embarked(id, true);
    w.set_unit_movement(id, Mp::from_whole(8));
    placement::relocate(&mut w, id, land);
    assert_eq!(w.unit(id).movement, Mp::from_whole(2));
}

// Standard 50, 12492. During placement the warrior has landed but
// still has four maximum moves (12500). After payment it has one of two.
#[test]
fn mana_remains_active_during_the_landing_cap() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let [sea, land] = [51, 52].map(PlotId::new);
    w.set_leader(actor, Some(c6_rules::Leader::Kupe));
    w.grant_tech(actor, TechKind::Shipbuilding);
    w.set_terrain(sea, Terrain::Coast, false);
    let home = PlotId::new(58);
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, home, None);
    crate::lifecycle::apply_found_city(&mut w, actor, settler, home, String::new());
    let id = spawn_unit(&mut w, actor, UnitKind::Warrior, sea, None);
    w.set_unit_embarked(id, true);
    let moves = Mp::from_whole(4);
    w.set_unit_movement(id, moves);
    w.set_unit_movement_start(id, moves);
    crate::visibility::refresh_all(&mut w);
    assert_eq!(max_movement(&state, id), moves);
    let landing = tactical_reach(
        &state,
        &mut SimRuntime::rebuild(&state),
        id,
        NavView::Actual,
        1,
    )
    .iter()
    .find(|a| a.plot == land)
    .unwrap()
    .unit_remaining;
    assert_eq!(landing, Some(Mp::ONE));
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        actor,
        Command::Movement(MovementOrder::MoveUnit { unit: id, to: land }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(id).unwrap().movement, Mp::ONE);
    assert_eq!(max_movement(sim.state(), id), Mp::from_whole(2));
}

#[test]
fn galley_with_one_move_can_return_onto_a_reef_in_a_swap() {
    let r = stock_rules();
    let mut s = GameState::new(
        Board::new(8, 6, false, Terrain::Coast),
        crate::GameSettings {
            content: r.content,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = w.add_player(String::new(), PlayerKind::Major, GovernmentKind::Chiefdom);
    let reef = PlotId::new(18);
    w.set_feature(reef, Feature::Reef);
    let first = spawn_unit(&mut w, actor, UnitKind::Galley, reef, None);
    let second = spawn_unit(&mut w, actor, UnitKind::Galley, PlotId::new(19), None);
    w.set_unit_movement(second, Mp::ONE);
    w.set_unit_has_moved(second, true);
    let steps = prepare_swap(&s, actor, first, PlotId::new(19)).unwrap();
    assert_eq!((steps[1].to, steps[1].cost), (reef, Mp::ONE));
}

// Standard turn 4, event 6070. Brussels spots a barbarian one step
// before the requested tile and still reaches its destination.
#[test]
fn city_state_warrior_continues_past_first_sight_of_an_enemy() {
    let rules = stock_rules();
    let mut state = GameState::new(
        Board::new(12, 9, false, Terrain::Grassland),
        crate::GameSettings {
            seed: 42,
            map_seed: 42,
            content: rules.content,
            speed: GameSpeed::Standard,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut world = state.world_mut(&mut context);
    for role in [
        PlayerKind::CityState,
        PlayerKind::Barbarian,
        PlayerKind::Major,
    ] {
        world.add_player(String::new(), role, GovernmentKind::Chiefdom);
    }
    let actor = PlayerId::new(0);
    let barb = PlayerId::new(1);
    let home = PlotId::new(48);
    let settler = spawn_unit(&mut world, actor, UnitKind::Settler, home, None);
    crate::lifecycle::apply_found_city(&mut world, actor, settler, home, String::new());
    spawn_unit(
        &mut world,
        PlayerId::new(2),
        UnitKind::Settler,
        PlotId::new(11),
        None,
    );
    let start = PlotId::new(51);
    let destination = PlotId::new(53);
    let enemy = PlotId::new(54);
    let unit = spawn_unit(&mut world, actor, UnitKind::Warrior, start, None);
    world.set_unit_movement(unit, Mp::from_whole(2));
    world.set_unit_movement_start(unit, world.unit(unit).movement);
    spawn_unit(&mut world, barb, UnitKind::Warrior, enemy, None);
    crate::visibility::refresh_all(&mut world);
    let mut sim = Simulator::from_snapshot(state);
    assert!(sim.state().is_at_war(actor, barb));
    assert!(
        !sim.state()
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(enemy.index())
    );
    let report = sim
        .execute(
            actor,
            Command::Movement(MovementOrder::MoveTo { unit, destination }),
        )
        .unwrap();
    assert_eq!(
        sim.state().units().get(unit).map(|u| u.plot),
        Some(destination),
        "{:?}",
        report
    );
    assert!(
        sim.state()
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(enemy.index())
    );
    assert_eq!(sim.state().units().get(unit).unwrap().plot, destination);
}

// Windows Online 36675 and Standard 46815. A projected route can look
// past obstructions but only an attack may target a visible opponent.
#[test]
fn projected_move_cannot_approach_a_visible_enemy_as_an_empty_tile() {
    projected_enemy_goal(true, true);
}

// Online 48363. The warrior has explored the tile but lost sight of it.
#[test]
fn tactical_move_rejects_a_hostile_builder_in_fog() {
    projected_enemy_goal(false, true);
}

// Standard 37069. A projected move can cross unexplored terrain, but
// an enemy on a discovered destination in fog stops it before departure.
#[test]
fn projected_move_rejects_a_hostile_warrior_in_fog() {
    projected_enemy_goal(false, false);
}

// Standard 43386. Placement rejects a builder's occupied stop
// in fog before the first step, even when the scout isn't visible.
#[test]
fn ordinary_ai_move_checks_an_explored_goal_in_fog_on_execution() {
    occupied_ai_goal(false);
}

// Standard 144907. A warrior cannot initiate an attack on a barbarian
// settler on an unexplored tile. Windows returned an empty path.
#[test]
fn ai_attack_move_checks_an_unexplored_goal_on_execution() {
    occupied_ai_goal(true);
}

fn occupied_ai_goal(attack: bool) {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(48), None);
    spawn_unit(
        &mut w,
        PlayerId::new(2),
        UnitKind::Settler,
        PlotId::new(11),
        None,
    );
    let start = PlotId::new(50);
    let destination = PlotId::new(56);
    let (mover, blocker) = if attack {
        (UnitKind::Warrior, UnitKind::Settler)
    } else {
        (UnitKind::Builder, UnitKind::Scout)
    };
    let unit = spawn_unit(&mut w, actor, mover, start, None);
    spawn_unit(&mut w, PlayerId::new(1), blocker, destination, None);
    if !attack {
        crate::visibility::survey_world(&mut w, actor);
    }
    crate::visibility::refresh_all(&mut w);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.discovered.contains(destination.index()), !attack);
    assert!(!p.visible.contains(destination.index()));
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.ordered(unit, destination, Policy::MOVE).is_none());
    let mut sim = Simulator::from_snapshot(state);
    let before = sim.state().units().get(unit).unwrap().movement;
    assert!(!before.is_zero());
    let order = if attack {
        MovementOrder::AttackMove { unit, destination }
    } else {
        MovementOrder::MoveTo { unit, destination }
    };
    sim.execute(actor, Command::Movement(order)).unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.plot, u.movement), (start, before));
    assert!(!u.has_pending_operation());
}

fn tactical_board() -> GameState {
    let r = stock_rules();
    let mut state = GameState::new(
        Board::new(12, 9, false, Terrain::Grassland),
        crate::GameSettings {
            seed: 42,
            map_seed: 42,
            content: r.content,
            speed: GameSpeed::Standard,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for role in [PlayerKind::Major, PlayerKind::Barbarian, PlayerKind::Major] {
        w.add_player(String::new(), role, GovernmentKind::Chiefdom);
    }
    state
}

// Windows 54, 1102838. Civilian slots are separate for land and sea.
#[test]
fn a_builder_can_stop_in_a_city_with_an_admiral() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let city = PlotId::new(51);
    w.set_terrain(PlotId::new(50), Terrain::Coast, false);
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, actor, settler, city, String::new());
    spawn_unit(&mut w, actor, UnitKind::GreatAdmiral, city, None);
    let builder = spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(52), None);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.ordered(builder, city, Policy::PROJECTED).is_some());
    spawn_unit(&mut w, actor, UnitKind::Builder, city, None);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.ordered(builder, city, Policy::PROJECTED).is_none());
}

// Windows 54, 509384. The first search crosses a hidden mountain.
// Retargeting that stop during UpdatePathCache fails before it is revealed.
#[test]
fn projected_movement_checks_hidden_terrain_only_as_a_destination() {
    for terrain in [Terrain::Mountain, Terrain::Coast, Terrain::Ocean] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        let hidden = PlotId::new(54);
        w.set_terrain(hidden, terrain, false);
        let unit = spawn_unit(&mut w, actor, UnitKind::Missionary, PlotId::new(49), None);
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        let path = q.ordered(unit, PlotId::new(55), Policy::PROJECTED).unwrap();
        assert!(path.iter().any(|step| step.plot == hidden));
        assert!(q.ordered(unit, hidden, Policy::PROJECTED).is_none());
    }
}

// Standard seed 45, 74147. The only route to the frontier passes
// through a friendly stack on the second turn and then a defender.
#[test]
fn tactical_order_can_reach_but_not_traverse_unexplored_terrain() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let stack = PlotId::new(51);
    let defender = PlotId::new(52);
    let goal = PlotId::new(53);
    w.set_terrain(stack, Terrain::Grassland, true);
    let warrior = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(49), None);
    spawn_unit(&mut w, actor, UnitKind::Warrior, stack, None);
    spawn_unit(&mut w, PlayerId::new(1), UnitKind::Warrior, defender, None);
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    w.set_plot_discovered(actor, goal, false);
    w.set_plot_visible(actor, goal, false);
    let mut q = SpatialQueries::new(w.state(), actor);
    let exposure = &[0; 108][..];
    let path = q
        .ordered(warrior, goal, Policy::KNOWN.avoiding_water(exposure))
        .unwrap();
    assert_eq!((path[1].plot, path[1].turn), (stack, 1));
    assert_eq!(path[2].plot, defender);
    assert_eq!(path[3].plot, goal);
    assert!(
        q.ordered(
            warrior,
            PlotId::new(54),
            Policy::KNOWN.avoiding_water(exposure)
        )
        .is_none()
    );
}

// Standard seed 43, event 25060. A peaceful stack out of sight
// makes a future stop costly for every kind of route.
#[test]
fn every_route_prices_stops_on_peaceful_stacks_in_fog() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let occupied = PlotId::new(53);
    let goal = PlotId::new(55);
    let warrior = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(49), None);
    w.set_unit_movement(warrior, Mp::from_whole(2));
    w.set_unit_movement_start(warrior, w.unit(warrior).movement);
    spawn_unit(&mut w, PlayerId::new(2), UnitKind::Warrior, occupied, None);
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    let player = w.state().players().get(actor).unwrap();
    assert!(
        player.discovered.contains(occupied.index()) && !player.visible.contains(occupied.index())
    );
    let mut q = SpatialQueries::new(w.state(), actor);
    let exposure = &[0; 108][..];
    let stops_on_stack = |path: &[Arrival]| {
        path.iter()
            .any(|a| a.plot == occupied && a.remaining.is_zero())
    };
    assert!(!stops_on_stack(
        q.ordered(warrior, goal, Policy::KNOWN.avoiding_water(exposure))
            .unwrap()
    ));
    // Seed 46, action 141407.
    assert!(!stops_on_stack(
        q.ordered(warrior, goal, Policy::PROJECTED).unwrap()
    ));
    // Seed 44, action 103307.
    assert!(!stops_on_stack(
        q.ordered(warrior, goal, Policy::explore(false, false))
            .unwrap()
    ));
    // Seed 45, action 58378.
    assert!(!stops_on_stack(
        q.ordered(warrior, goal, Policy::MOVE).unwrap()
    ));
}

// Standard 42, 382963. Another major founded a city on an explored
// tile in fog. Open borders do not grant city entry.
#[test]
fn exploration_cannot_cross_a_new_peaceful_city_in_fog() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let host = PlayerId::new(2);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    w.set_met(actor, host);
    w.set_open_borders(host, actor, true);
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(49), None);
    crate::visibility::survey_world(&mut w, actor);
    let city = PlotId::new(55);
    let settler = spawn_unit(&mut w, host, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, host, settler, city, String::new());
    crate::visibility::refresh_all(&mut w);
    let player = w.state().players().get(actor).unwrap();
    assert!(player.discovered.contains(city.index()) && !player.visible.contains(city.index()));
    let mut q = SpatialQueries::new(w.state(), actor);
    let goal = PlotId::new(58);
    assert!(
        q.ordered(scout, goal, Policy::explore(false, false))
            .is_none()
    );
}

// Standard 55583. The only land crossing passes through a city in fog.
// A scout can plan to cross it, but must check again on seeing the city.
#[test]
fn exploration_can_plan_through_a_city_out_of_sight() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let city = PlotId::new(55);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, owner, settler, city, String::new());
    let builder = spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(50), None);
    let archer = spawn_unit(&mut w, actor, UnitKind::Archer, PlotId::new(50), None);
    w.link_escort(archer, builder);
    for id in [archer, builder] {
        w.set_unit_movement(id, Mp::from_whole(2));
        w.set_unit_movement_start(id, w.unit(id).movement);
    }
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(49), None);
    w.set_unit_movement(scout, Mp::from_whole(3));
    w.set_unit_movement_start(scout, w.unit(scout).movement);
    crate::visibility::survey_world(&mut w, actor);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(&mut w);
    let player = w.state().players().get(actor).unwrap();
    assert!(player.discovered.contains(city.index()) && !player.visible.contains(city.index()));
    let mut q = SpatialQueries::new(w.state(), actor);
    let goal = PlotId::new(58);
    let path = q
        .ordered(scout, goal, Policy::explore(false, false))
        .unwrap();
    assert!(path.iter().any(|a| a.plot == city && a.turn > 0));
    assert!(
        q.ordered(scout, goal, Policy::MOVE)
            .unwrap()
            .iter()
            .any(|a| a.plot == city)
    );
    assert!(q.ordered(scout, city, Policy::MOVE).is_none());

    // Standard seed 44, 131934. A ranged escort prevents the builder's
    // 0x9001 order from projecting a path through a hostile city in fog.
    let exposure = &[0; 108][..];
    assert!(
        q.ordered(scout, goal, Policy::KNOWN.avoiding_water(exposure))
            .is_some()
    );
    assert!(
        q.ordered(builder, goal, Policy::KNOWN.avoiding_water(exposure))
            .is_none()
    );

    // Standard 45, 204042. With no escort and no flags, a slinger
    // still has to go around the city. The scout may plan through it.
    let scout = w.state().units().get(scout).unwrap();
    assert!(search::move_to(w.state(), &mut rt, scout, goal).is_some());
    let slinger = spawn_unit(&mut w, actor, UnitKind::Slinger, PlotId::new(51), None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(&mut w);
    assert!(
        !w.state()
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(city.index())
    );
    let slinger = w.state().units().get(slinger).unwrap();
    assert!(search::move_to(w.state(), &mut rt, slinger, goal).is_none());
}

fn projected_enemy_goal(visible: bool, known_only: bool) {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(48), None);
    spawn_unit(
        &mut w,
        PlayerId::new(2),
        UnitKind::Settler,
        PlotId::new(11),
        None,
    );
    let start = PlotId::new(51);
    let destination = PlotId::new(53);
    w.set_terrain(PlotId::new(52), Terrain::Grassland, true);
    let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, start, None);
    w.set_unit_movement(unit, Mp::from_whole(2));
    w.set_unit_movement_start(unit, w.unit(unit).movement);
    if visible {
        spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(54), None);
    }
    let kind = if visible || !known_only {
        UnitKind::Warrior
    } else {
        UnitKind::Builder
    };
    spawn_unit(&mut w, PlayerId::new(1), kind, destination, None);
    crate::visibility::refresh_all(&mut w);
    w.set_plot_discovered(actor, destination, true);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(
        visible,
        sim.state()
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(destination.index())
    );
    sim.execute(
        actor,
        Command::Movement(MovementOrder::ProjectedMove {
            unit,
            destination,
            known_only,
            avoid_land_danger: false,
            avoid_hostile: false,
        }),
    )
    .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.plot, u.movement), (start, Mp::from_whole(2)));
    assert!(!u.has_pending_operation());
}

// Windows Standard 86952. The scout can voluntarily stop one tile
// early to keep enough movement to pass through a friendly stack.
#[test]
fn exploration_can_wait_before_crossing_an_occupied_tile() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(49), None);
    spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(52), None);
    w.set_unit_movement(scout, Mp::from_whole(3));
    w.set_unit_movement_start(scout, w.unit(scout).movement);
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q
        .ordered(scout, PlotId::new(53), Policy::explore(false, false))
        .unwrap();
    assert_eq!((path[1].turn, path[1].remaining), (0, Mp::ZERO));
    assert_eq!((path[2].turn, path[2].remaining), (1, Mp::from_whole(2)));
    assert!(!path[2].can_stop);
    assert_eq!(path[3].turn, 1);
}

// Both 0x1008 and 0x100a avoid danger. Only the latter rejects
// expansion from enemy territory, even when the plot is unknown.
#[test]
fn projected_path_can_end_but_not_continue_in_hostile_territory() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(2);
    let [start, border, goal, center] = [51, 52, 53, 57].map(PlotId::new);
    let settler = spawn_unit(&mut w, enemy, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, enemy, settler, center, String::new());
    w.claim_plot_for_city(city, border);
    w.set_war(actor, enemy, true);
    let unit = spawn_unit(&mut w, actor, UnitKind::Scout, start, None);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    crate::visibility::survey_world(&mut w, actor);
    w.set_plot_visible(actor, border, false);
    w.set_plot_discovered(actor, border, false);
    let mut q = SpatialQueries::new(w.state(), actor);
    let safe = Policy::projected(false, true, true);
    assert!(q.ordered(unit, border, safe).is_some());
    assert!(q.ordered(unit, goal, safe).is_none());
    assert!(
        q.ordered(unit, goal, Policy::projected(false, true, false))
            .is_some()
    );
}

// A visible barbarian controls the only exit even when the order is
// allowed to plan through unknown tiles (XP2 flags 0x100a).
#[test]
fn projected_builder_checks_capture_risk_without_known_only() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let start = PlotId::new(51);
    let destination = PlotId::new(53);
    for i in 0..108 {
        if !(48..60).contains(&i) && i != 64 {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(48), None);
    spawn_unit(
        &mut w,
        PlayerId::new(2),
        UnitKind::Settler,
        PlotId::new(59),
        None,
    );
    let unit = spawn_unit(&mut w, actor, UnitKind::Builder, start, None);
    w.set_unit_movement(unit, Mp::from_whole(2));
    w.set_unit_movement_start(unit, w.unit(unit).movement);
    spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Warrior,
        PlotId::new(64),
        None,
    );
    crate::visibility::refresh_all(&mut w);
    for avoid_land_danger in [true, false] {
        let mut sim = Simulator::from_snapshot(state.clone());
        sim.execute(
            actor,
            Command::Movement(MovementOrder::ProjectedMove {
                unit,
                destination,
                known_only: false,
                avoid_land_danger,
                avoid_hostile: true,
            }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!(
            u.plot,
            if avoid_land_danger {
                start
            } else {
                PlotId::new(52)
            }
        );
    }
}

// Standard 46, 248375. The galley can approach a threatened coast
// even when its next turn must begin by crossing the firing line.
#[test]
fn known_naval_move_can_approach_threatened_water() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    for i in 49..=54 {
        w.set_terrain(PlotId::new(i), Terrain::Coast, false);
    }
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(48), None);
    spawn_unit(
        &mut w,
        PlayerId::new(2),
        UnitKind::Settler,
        PlotId::new(59),
        None,
    );
    spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(55), None);
    spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Archer,
        PlotId::new(66),
        None,
    );
    let unit = spawn_unit(&mut w, actor, UnitKind::Galley, PlotId::new(49), None);
    w.set_unit_movement(unit, Mp::from_whole(3));
    w.set_unit_movement_start(unit, w.unit(unit).movement);
    let destination = PlotId::new(54);
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    let influence = q.observed_influence();
    assert!(influence[53] > 0);
    assert!(
        q.ordered(unit, destination, Policy::KNOWN.avoiding_water(&influence))
            .is_none()
    );
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        actor,
        Command::Movement(MovementOrder::ProjectedMove {
            unit,
            destination,
            known_only: true,
            avoid_land_danger: false,
            avoid_hostile: false,
        }),
    )
    .unwrap();
    let ship = sim.state().units().get(unit).unwrap();
    assert_eq!(ship.plot, PlotId::new(52));
    assert!(ship.movement.is_zero());
    assert!(ship.has_pending_operation());
}

// Standard 45, 236361. An issued move charges embarkation at a
// land-to-water frontier.
#[test]
fn builder_move_pays_to_embark_on_the_first_unknown_coast() {
    let r = stock_rules();
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let coast = PlotId::new(52);
    w.set_terrain(coast, Terrain::Coast, false);
    w.grant_tech(actor, r.embark_tech.unwrap());
    let unit = spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(51), None);
    crate::visibility::refresh_all(&mut w);
    w.set_plot_visible(actor, coast, false);
    w.set_plot_discovered(actor, coast, false);
    let mut q = SpatialQueries::new(w.state(), actor);
    let step = q.ordered(unit, coast, Policy::MOVE).unwrap()[0];
    assert_eq!((step.embarked, step.remaining), (true, Mp::ZERO));
}

// Windows 58, 417968. Before Shipbuilding, the sea refill is zero.
// A missionary still has its remaining land movement at the frontier.
#[test]
fn unknown_water_preserves_the_current_budget_before_shipbuilding() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let unit = spawn_unit(&mut w, actor, UnitKind::Missionary, PlotId::new(51), None);
    let coast = PlotId::new(52);
    w.set_terrain(coast, Terrain::Coast, false);
    w.set_plot_visible(actor, coast, false);
    w.set_plot_discovered(actor, coast, false);
    let mut q = SpatialQueries::new(w.state(), actor);
    let step = q.ordered(unit, coast, Policy::PROJECTED).unwrap()[0];
    assert_eq!((step.turn, step.remaining), (0, Mp::from_whole(3)));
}

// Windows 53, 490015. The unseen corridor starts on land and ends
// at sea. The step back into known water costs one, not an embarkation.
#[test]
fn entering_known_water_from_an_unexplored_coast_costs_one() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let [start, land, coast, goal] = [49, 50, 51, 52].map(PlotId::new);
    w.set_terrain(coast, Terrain::Coast, false);
    w.set_terrain(goal, Terrain::Coast, false);
    w.grant_tech(actor, stock_rules().embark_tech.unwrap());
    let unit = spawn_unit(&mut w, actor, UnitKind::Missionary, start, None);
    w.set_unit_movement(unit, Mp::from_whole(4));
    w.set_unit_movement_start(unit, Mp::from_whole(4));
    crate::visibility::survey_world(&mut w, actor);
    for p in [land, coast] {
        w.set_plot_visible(actor, p, false);
        w.set_plot_discovered(actor, p, false);
    }
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q.ordered(unit, goal, Policy::MOVE).unwrap();
    assert_eq!(path.len(), 3);
    assert_eq!((path[2].turn, path[2].remaining), (0, Mp::ONE));
}

// Windows 54, 1029661. The last half point pays the shore exit in fog.
#[test]
fn the_exit_charge_replaces_the_step_between_two_unexplored_tiles() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let [start, coast, goal] = [51, 52, 53].map(PlotId::new);
    for p in w.state().board().geometry().neighbors_raw(start) {
        if p != coast {
            w.set_terrain(p, Terrain::Mountain, false);
        }
    }
    w.set_terrain(coast, Terrain::Coast, false);
    w.set_terrain(goal, Terrain::Coast, false);
    w.grant_tech(actor, TechKind::Shipbuilding);
    w.grant_tech(actor, TechKind::SquareRigging);
    let unit = spawn_unit(&mut w, actor, UnitKind::Cavalry, start, None);
    w.set_unit_movement(unit, Mp::from_q8(896));
    crate::visibility::refresh_all(&mut w);
    for p in [coast, goal] {
        w.set_plot_visible(actor, p, false);
        w.set_plot_discovered(actor, p, false);
    }
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q.ordered(unit, goal, Policy::MOVE).unwrap();
    assert_eq!((path[0].plot, path[0].exit_cost), (coast, Mp::from_q8(128)));
    assert_eq!((path[1].turn, path[1].remaining), (0, Mp::ZERO));
}

// Windows 53, 1148648. Disembarking onto a friendly religious unit
// changes the live price of the next step before the stack is resolved.
#[test]
fn transit_over_a_friendly_apostle_reprices_the_next_embarkation() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let [home, start, land, goal] = [49, 51, 52, 53].map(PlotId::new);
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, home, None);
    let city = crate::lifecycle::apply_found_city(&mut w, actor, settler, home, String::new());
    for p in [start, goal] {
        w.set_terrain(p, Terrain::Coast, false);
        w.claim_plot_for_city(city, p);
    }
    w.grant_tech(actor, TechKind::Shipbuilding);
    spawn_unit(&mut w, actor, UnitKind::Apostle, land, None);
    let unit = spawn_unit(&mut w, actor, UnitKind::Apostle, start, None);
    w.set_unit_embarked(unit, true);
    w.set_unit_movement(unit, Mp::from_whole(2));
    let mut cursor = Cursor::new(w.state(), *w.unit(unit)).unwrap();
    let landing = prepare_from(w.state(), &cursor, land, true, false).unwrap();
    cursor.transit(w.state(), landing);
    assert_eq!(cursor.current.movement, Mp::ONE);
    assert!(matches!(
        prepare_from(w.state(), &cursor, goal, false, false),
        Err(MoveError::InsufficientMovement)
    ));
}

// Windows 54, 526394. Norway's scout starts with three land moves.
// The one-point exit charge is added on top of the control-zone cost.
#[test]
fn shore_exit_cost_can_delay_entry_into_a_control_zone() {
    let actor = PlayerId::new(0);
    let [start, shore, goal, enemy] = [51, 52, 53, 54].map(PlotId::new);
    for controlled in [false, true] {
        let mut state = tactical_board();
        let mut context = SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 0..108 {
            if !(51..=54).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_terrain(shore, Terrain::Coast, false);
        w.set_terrain(goal, Terrain::Coast, false);
        w.set_leader(actor, Some(c6_rules::Leader::HaraldVarangian));
        w.grant_tech(actor, TechKind::Shipbuilding);
        let unit = spawn_unit(&mut w, actor, UnitKind::Scout, start, None);
        if controlled {
            spawn_unit(&mut w, PlayerId::new(1), UnitKind::Warrior, enemy, None);
        }
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        w.set_plot_visible(actor, enemy, true);
        let mut query = SpatialQueries::new(w.state(), actor);
        let path = query.ordered(unit, goal, Policy::MOVE).unwrap();
        assert_eq!(path[0].plot, shore);
        assert_eq!(path[1].turn, u32::from(controlled));
    }
}

// Windows 52, 426292. An archer that started embarked has already
// disembarked by the time it reaches the edge of the explored area.
#[test]
fn exploring_land_after_landing_does_not_embark_again() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let [start, shore, goal] = [49, 50, 51].map(PlotId::new);
    w.set_terrain(start, Terrain::Coast, false);
    w.grant_tech(actor, stock_rules().embark_tech.unwrap());
    let unit = spawn_unit(&mut w, actor, UnitKind::Archer, start, None);
    w.set_unit_embarked(unit, true);
    crate::visibility::survey_world(&mut w, actor);
    w.set_plot_visible(actor, goal, false);
    w.set_plot_discovered(actor, goal, false);
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q
        .ordered(unit, goal, Policy::explore(false, false))
        .unwrap();
    assert_eq!(path[0].plot, shore);
    assert!(!path[1].embarked);
    assert_eq!(path[1].remaining, Mp::ONE);
}

// Standard seed 46, 109868. An unrevealed coast is a valid search
// node, but a known shore beyond it must admit a landing.
#[test]
fn returning_from_unexplored_coast_checks_embarkation_and_cliffs() {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let start = PlotId::new(51);
    let coast = PlotId::new(52);
    let goal = PlotId::new(53);
    for (embark, cliff) in [(false, false), (true, false), (true, true)] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for p in w.state().board().geometry().neighbors_raw(coast) {
            if p != start && p != goal {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        for p in w.state().board().geometry().neighbors_raw(start) {
            if p != coast {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        w.set_terrain(coast, Terrain::Coast, false);
        if embark {
            w.grant_tech(actor, r.embark_tech.unwrap());
        }
        if cliff {
            w.set_cliff(coast, Direction::East);
        }
        let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, start, None);
        crate::visibility::refresh_all(&mut w);
        w.set_plot_visible(actor, coast, false);
        w.set_plot_discovered(actor, coast, false);
        let mut q = SpatialQueries::new(w.state(), actor);
        assert_eq!(
            q.ordered(unit, coast, Policy::PROJECTED).unwrap()[0].plot,
            coast
        );
        assert_eq!(
            q.ordered(unit, goal, Policy::MOVE).is_some(),
            embark && !cliff
        );
        assert_eq!(
            q.ordered(unit, goal, Policy::PROJECTED).is_some(),
            embark && !cliff
        );
        assert_eq!(
            q.ordered(unit, goal, Policy::ATTACK).is_some(),
            embark && !cliff
        );
    }
}

// Standard seed 46, 94097. A builder cleared the woods at (42,10)
// outside barbarian sight, and the scout's route used flat ground.
#[test]
fn exploration_prices_woods_cleared_in_fog() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let goal = PlotId::new(52);
    w.set_feature(goal, Feature::Woods);
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(51), None);
    w.set_unit_movement(scout, Mp::from_whole(3));
    w.set_unit_movement_start(scout, w.unit(scout).movement);
    crate::visibility::refresh_all(&mut w);
    w.set_plot_visible(actor, goal, false);
    w.set_feature(goal, Feature::None);
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q
        .ordered(scout, goal, Policy::explore(false, false))
        .unwrap();
    assert_eq!(path[0].remaining, Mp::from_whole(2));
}

// Standard seed 45, action 49091. Entering unseen woods from a known
// tile costs two moves, but from another unseen tile costs just one.
#[test]
fn exploration_prices_roughness_only_on_the_first_unknown_step() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let middle = PlotId::new(52);
    let goal = PlotId::new(53);
    w.set_feature(middle, Feature::Woods);
    w.set_terrain(goal, Terrain::Grassland, true);
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(51), None);
    w.set_unit_movement(scout, Mp::from_whole(3));
    w.set_unit_movement_start(scout, w.unit(scout).movement);
    crate::visibility::refresh_all(&mut w);
    for p in [middle, goal] {
        w.set_plot_discovered(actor, p, false);
        w.set_plot_visible(actor, p, false);
    }
    let mut q = SpatialQueries::new(w.state(), actor);
    let issued = q
        .ordered(scout, goal, Policy::explore(false, false))
        .unwrap();
    assert_eq!(issued.len(), 2);
    assert_eq!((issued[0].plot, issued[0].remaining), (middle, Mp::ONE));
    assert_eq!((issued[1].turn, issued[1].remaining), (0, Mp::ZERO));
    // With no exploration flag the same first edge is still priced.
    assert_eq!(
        q.ordered(scout, middle, Policy::MOVE).unwrap()[0].remaining,
        Mp::ONE
    );
}

// Standard seed 45, 58378. The scout entered an undiscovered city
// across a river for one move. Further on, a river on the edge back
// into explored land still counted against the scout's balance.
#[test]
fn ordinary_order_prices_city_entry_and_known_river_on_return() {
    for city in [true, false] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        let start = PlotId::new(51);
        let middle = PlotId::new(52);
        let goal = PlotId::new(53);
        for i in 0..108 {
            if !(48..60).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        if city {
            w.set_terrain(middle, Terrain::Grassland, true);
            w.set_river(start, Direction::East);
            let owner = PlayerId::new(2);
            let settler = spawn_unit(&mut w, owner, UnitKind::Settler, middle, None);
            crate::lifecycle::apply_found_city(&mut w, owner, settler, middle, String::new());
        } else {
            w.set_river(middle, Direction::East);
        }
        let scout = spawn_unit(&mut w, actor, UnitKind::Scout, start, None);
        w.set_unit_movement(scout, Mp::from_whole(3));
        w.set_unit_movement_start(scout, w.unit(scout).movement);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        w.set_plot_discovered(actor, middle, false);
        w.set_plot_visible(actor, middle, false);
        let unit = w.state().units().get(scout).unwrap();
        // A neutral city is blocked by the AI's live destination check.
        // The player's path prices the hidden tile from the observed map.
        if city {
            assert!(search::move_to(w.state(), &mut rt, unit, middle).is_none());
            assert!(
                SpatialQueries::new(w.state(), actor)
                    .ordered(scout, middle, Policy::PROJECTED)
                    .is_none()
            );
            w.set_human_difficulty(actor, Some(c6_rules::Difficulty::Prince));
        }
        let unit = w.state().units().get(scout).unwrap();
        let target = if city { middle } else { goal };
        let path = search::move_to(w.state(), &mut rt, unit, target).unwrap();
        assert_eq!(
            (path[0].plot, path[0].remaining),
            (middle, Mp::from_whole(2))
        );
        if !city {
            assert_eq!(path[1].turn, 1);
        }
    }
}

// Standard seed 45, 89000. A scout approaching the hidden city
// at (65,33) pays control to enter the known hill at (66,32).
#[test]
fn barbarian_exploration_prices_hidden_city_control() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    let city = PlotId::new(64);
    let goal = PlotId::new(52);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, owner, settler, city, String::new());
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(51), None);
    w.set_unit_movement(scout, Mp::from_whole(3));
    w.set_unit_movement_start(scout, w.unit(scout).movement);
    crate::visibility::refresh_all(&mut w);
    w.set_plot_discovered(actor, city, false);
    w.set_plot_visible(actor, city, false);
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q
        .ordered(scout, goal, Policy::explore(false, false))
        .unwrap();
    assert_eq!((path[0].plot, path[0].remaining), (goal, Mp::ZERO));
}

// Standard 45, 200853. The scout crossed this ground before the
// encampment was built, and its route pays for control in fog.
#[test]
fn barbarian_exploration_checks_an_encampment_completed_in_fog() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    let [center, post, goal, start] = [66, 64, 52, 51].map(PlotId::new);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, owner, settler, center, String::new());
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, start, None);
    let escort_start = PlotId::new(63);
    let guard = spawn_unit(&mut w, actor, UnitKind::Archer, escort_start, None);
    let captive = spawn_unit(&mut w, actor, UnitKind::Settler, escort_start, None);
    w.link_escort(guard, captive);
    crate::visibility::refresh_all(&mut w);
    w.set_plot_visible(actor, post, false);
    w.claim_plot_for_city(city, post);
    crate::economy::complete_item(
        &mut w,
        city,
        crate::state::ProductionItem::District {
            kind: DistrictKind::Encampment,
            plot: post,
        },
    );
    let district = w.state().board().district(post).unwrap();
    for pillaged in [false, true] {
        w.set_district_pillaged(district, pillaged);
        let mut q = SpatialQueries::new(w.state(), actor);
        let path = q
            .ordered(scout, goal, Policy::explore(false, false))
            .unwrap();
        assert_eq!(path[0].remaining.is_zero(), !pillaged);
        // Standard 43, 215626. The known route pays the same control
        // and a ranged escort cannot enter the intact enemy encampment.
        let known = q.ordered(scout, goal, Policy::KNOWN).unwrap();
        assert_eq!(known[0].remaining.is_zero(), !pillaged);
        for policy in [Policy::KNOWN, Policy::PROJECTED] {
            assert_eq!(q.ordered(captive, post, policy).is_some(), pillaged);
        }
    }
}

// Standard 46 event 55727 charges control entering the first unknown
// plot. Standard 43 event 29589 skips it between two unknown plots.
#[test]
fn scout_prices_control_when_either_end_of_the_step_is_discovered() {
    for (known_middle, known_goal) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        let middle = PlotId::new(52);
        let goal = PlotId::new(53);
        let enemy = PlotId::new(64);
        for i in 0..108 {
            if !(48..60).contains(&i) && i != enemy.index() as u32 {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        let scout = spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(51), None);
        w.set_unit_movement(scout, Mp::from_whole(3));
        w.set_unit_movement_start(scout, w.unit(scout).movement);
        spawn_unit(&mut w, PlayerId::new(1), UnitKind::Spearman, enemy, None);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        assert!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(enemy.index())
        );
        for (p, discovered) in [(middle, known_middle), (goal, known_goal)] {
            w.set_plot_visible(actor, p, false);
            if !discovered {
                w.set_plot_discovered(actor, p, false);
            }
        }
        let unit = w.state().units().get(scout).unwrap();
        let path = search::move_to(w.state(), &mut rt, unit, goal).unwrap();
        assert_eq!(path[0].plot, middle);
        assert_eq!(path[0].remaining, Mp::ZERO);
        assert_eq!(path[1].turn, 1);
        assert_eq!(
            path[1].remaining,
            if known_middle || known_goal {
                Mp::ZERO
            } else {
                Mp::from_whole(2)
            }
        );
    }
}

// Standard 206994. The goal costs two points and holds a friendly
// settler. A direct arrival today must not become a detour to tomorrow.
#[test]
fn projected_builder_cannot_detour_around_a_blocked_destination() {
    let actor = PlayerId::new(0);
    let goal = PlotId::new(51);
    for start in [49, 50] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_terrain(goal, Terrain::Plains, false);
        w.set_feature(goal, Feature::Rainforest);
        spawn_unit(&mut w, actor, UnitKind::Settler, goal, None);
        let unit = spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(start), None);
        w.set_unit_movement(unit, Mp::from_whole(2));
        w.set_unit_movement_start(unit, w.unit(unit).movement);
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        let risk = q.civilian_danger();
        let path = q.ordered(unit, goal, Policy::PROJECTED.avoiding(&risk.for_goal(goal)));
        if start == 50 {
            assert!(path.is_none());
            // A dangerous destination must still abort on the stack,
            // even when an indirect path could arrive on a later turn.
            let mut exposed = risk.for_goal(goal).into_owned();
            exposed[goal.index()] = 1;
            assert!(
                q.ordered(unit, goal, Policy::PROJECTED.avoiding(&exposed))
                    .is_none()
            );
        } else {
            let end = path.unwrap().last().unwrap();
            assert_eq!((end.plot, end.turn), (goal, 1));
        }
    }
}

// Standard 117665. A hill occupied by a friendly unit is the only
// approach to the visible defender. The blocker matters this turn only.
#[test]
fn projected_approach_checks_the_stack_on_the_arrival_turn() {
    for start in [49, 50] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        for i in 0..108 {
            if !(48..60).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        let stack = PlotId::new(51);
        let defender = PlotId::new(52);
        w.set_terrain(stack, Terrain::Grassland, true);
        spawn_unit(&mut w, actor, UnitKind::Warrior, stack, None);
        spawn_unit(&mut w, PlayerId::new(1), UnitKind::Warrior, defender, None);
        let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(start), None);
        w.set_unit_movement(unit, Mp::from_whole(2));
        w.set_unit_movement_start(unit, w.unit(unit).movement);
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        assert!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(defender.index())
        );
        let mut q = SpatialQueries::new(w.state(), actor);
        let path = q.ordered(unit, PlotId::new(53), Policy::KNOWN);
        if start == 50 {
            assert!(path.is_none());
        } else {
            let path = path.unwrap();
            assert_eq!((path[1].plot, path[1].turn), (stack, 1));
            assert_eq!(path[2].plot, defender);
        }
    }
}

// Standard seed 43, 42961. A settler and slinger can plan through
// their capital despite the threat to a builder on that city tile.
#[test]
fn city_center_protects_civilians_without_erasing_attack_danger() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let city = PlotId::new(52);
    let field = PlotId::new(53);
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, actor, settler, city, String::new());
    for plot in [city, field] {
        spawn_unit(&mut w, actor, UnitKind::Builder, plot, None);
    }
    spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Warrior,
        PlotId::new(64),
        None,
    );
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.next_turn_danger()[city.index()] > 0);
    let risk = q.capture_risk();
    assert_eq!(risk[city.index()], 0);
    assert!(risk[field.index()] > 0);
}

// Standard seed 45, 93369. A builder can move to a tile held by a
// warrior when the AI assessed danger, despite a nearby hostile scout.
#[test]
fn military_defender_protects_a_destination_from_capture_but_not_attack() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let guarded = PlotId::new(52);
    let exposed = PlotId::new(53);
    let guard = spawn_unit(&mut w, actor, UnitKind::Warrior, guarded, None);
    spawn_unit(&mut w, actor, UnitKind::Builder, exposed, None);
    spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Scout,
        PlotId::new(64),
        None,
    );
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.next_turn_danger()[guarded.index()] > 0);
    let risk = q.capture_risk();
    assert_eq!(risk[guarded.index()], 0);
    assert!(risk[exposed.index()] > 0);

    // Standard seed 42, 81086. A nearly defeated guard cannot
    // protect the settler when the forecast attack would kill it.
    w.set_unit_hp(guard, 3);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.capture_risk()[guarded.index()] > 0);

    // Standard 46, 193554. A healthy third-party warrior can be
    // attacked by the scout, but cannot cover our builder.
    w.set_unit_hp(guard, crate::state::Unit::MAX_HP);
    w.transfer_unit(guard, PlayerId::new(2));
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.capture_risk()[guarded.index()] > 0);
}

// Standard 44, 284097. The archer moves before the builder's pending
// order runs. A horseman can now reach one tile beyond that post.
#[test]
fn activation_risk_stays_fixed_when_a_guard_moves() {
    let actor = PlayerId::new(0);
    let post = PlotId::new(52);
    let behind = PlotId::new(53);
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for i in 0..108 {
        if !(48..=53).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let start = PlotId::new(48);
    spawn_unit(&mut w, actor, UnitKind::Builder, start, None);
    let guard = spawn_unit(&mut w, actor, UnitKind::Archer, post, None);
    spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Horseman,
        PlotId::new(49),
        None,
    );
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    let risk = q.civilian_danger();
    assert_eq!(risk.levels[behind.index()], 0);
    assert!(risk.for_goal(behind)[post.index()] > 0);
    w.move_unit(guard, start);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.civilian_danger().levels[behind.index()] > 0);
    assert_eq!(risk.levels[behind.index()], 0);
    assert_eq!(risk.for_goal(post)[post.index()], 0);
    assert!(risk.for_goal(behind)[post.index()] > 0);
}

// Standard 46, 163510–163584. The warrior leaves its post and an
// archer kills the adjacent threat before the builder chooses a route.
#[test]
fn a_vacated_post_protects_only_the_requested_destination() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let start = PlotId::new(51);
    let post = PlotId::new(52);
    let attacker = PlotId::new(53);
    for i in 0..108 {
        if !(51..=53).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    w.set_terrain(post, Terrain::Grassland, true);
    let builder = spawn_unit(&mut w, actor, UnitKind::Builder, start, None);
    let guard = spawn_unit(&mut w, actor, UnitKind::Warrior, post, None);
    let enemy = spawn_unit(&mut w, PlayerId::new(1), UnitKind::Warrior, attacker, None);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    let initial = q.civilian_danger();
    assert!(
        q.ordered(
            builder,
            post,
            Policy::PROJECTED.avoiding(&initial.for_goal(post))
        )
        .is_some()
    );
    w.move_unit(guard, start);
    w.remove_unit(enemy);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(
        q.ordered(
            builder,
            post,
            Policy::PROJECTED.avoiding(&initial.for_goal(post))
        )
        .is_some()
    );
    assert!(
        q.ordered(
            builder,
            attacker,
            Policy::PROJECTED.avoiding(&initial.for_goal(attacker))
        )
        .is_none()
    );
    let refreshed = q.civilian_danger();
    assert!(
        q.ordered(
            builder,
            attacker,
            Policy::PROJECTED.avoiding(&refreshed.for_goal(attacker))
        )
        .is_some()
    );
}

// Standard 43, event 65738. The issued attack order can approach a
// distant defender, but a ranged unit cannot claim a melee attack.
#[test]
fn ranged_attack_move_approaches_without_entering_the_defenders_plot() {
    for origin in [50, 51] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        for (owner, plot) in [(actor, 48), (PlayerId::new(2), 11)] {
            spawn_unit(&mut w, owner, UnitKind::Settler, PlotId::new(plot), None);
        }
        let [start, stop, destination] = [origin, 51, 52].map(PlotId::new);
        w.set_feature(stop, Feature::Marsh);
        let unit = spawn_unit(&mut w, actor, UnitKind::Slinger, start, None);
        let defender = spawn_unit(
            &mut w,
            PlayerId::new(1),
            UnitKind::Spearman,
            destination,
            None,
        );
        crate::visibility::refresh_all(&mut w);
        assert!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(destination.index())
        );
        let mut q = SpatialQueries::new(w.state(), actor);
        assert!(q.ordered(unit, destination, Policy::PREVIEW).is_none());
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(
            actor,
            Command::Movement(MovementOrder::AttackMove { unit, destination }),
        )
        .unwrap();
        let slinger = sim.state().units().get(unit).unwrap();
        assert_eq!(slinger.plot, stop);
        assert_eq!(slinger.movement.is_zero(), start != stop);
        assert_eq!(slinger.attacks_remaining, 1);
        assert_eq!(sim.state().units().get(defender).unwrap().hp, 100);
    }
}

// Standard seed 45, 95156 and 95189. The slinger approaches the
// warrior, then repeats the order while adjacent before firing.
#[test]
fn ranged_attack_move_approaches_without_spending_the_shot() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let destination = PlotId::new(53);
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(48), None);
    spawn_unit(
        &mut w,
        PlayerId::new(2),
        UnitKind::Settler,
        PlotId::new(11),
        None,
    );
    let unit = spawn_unit(&mut w, actor, UnitKind::Slinger, PlotId::new(51), None);
    w.set_unit_movement(unit, Mp::from_whole(2));
    w.set_unit_movement_start(unit, w.unit(unit).movement);
    w.set_unit_attacks_remaining(unit, 1);
    let enemy = spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Warrior,
        destination,
        None,
    );
    crate::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    for _ in 0..2 {
        sim.execute(
            actor,
            Command::Movement(MovementOrder::AttackMove { unit, destination }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!((u.plot, u.movement), (PlotId::new(52), Mp::from_whole(1)));
        assert_eq!(u.attacks_remaining, 1);
        assert!(!u.has_pending_operation());
        assert_eq!(sim.state().units().get(enemy).unwrap().hp, 100);
    }
}

// Standard 42, 139770 and 46, 197438. Control on the second or the
// first step leaves a scout able to threaten a third flat tile. The
// same three movement points do not pay for woods on the last edge.
#[test]
fn civilian_capture_after_control_checks_the_final_edge_cost() {
    let actor = PlayerId::new(0);
    let goal = PlotId::new(53);
    for (guard, feature) in [
        (64, Feature::None),
        (64, Feature::Woods),
        (63, Feature::None),
        (63, Feature::Woods),
    ] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 0..108 {
            if !(49..=53).contains(&i) && i != guard {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_feature(goal, feature);
        spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(49), None);
        spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(guard), None);
        spawn_unit(
            &mut w,
            PlayerId::new(1),
            UnitKind::Scout,
            PlotId::new(50),
            None,
        );
        crate::visibility::survey_world(&mut w, PlayerId::new(1));
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        assert_eq!(q.capture_risk()[goal.index()] > 0, feature == Feature::None);
    }
}

// Standard 44, 253163. The scout can attack a guard on either
// tile, but only has one movement point left to enter an empty tile.
#[test]
fn guarded_intermediate_step_checks_the_attackers_remaining_movement() {
    let actor = PlayerId::new(0);
    for feature in [Feature::None, Feature::Woods] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 0..108 {
            if !(49..=54).contains(&i) && i != 64 {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        let post = PlotId::new(53);
        w.set_feature(post, feature);
        let builder = spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(64), None);
        spawn_unit(&mut w, actor, UnitKind::Warrior, post, None);
        spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(49), None);
        spawn_unit(
            &mut w,
            PlayerId::new(1),
            UnitKind::Scout,
            PlotId::new(50),
            None,
        );
        crate::visibility::survey_world(&mut w, PlayerId::new(1));
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        let risk = q.civilian_danger();
        assert!(
            q.ordered(
                builder,
                post,
                Policy::PROJECTED.avoiding(&risk.for_goal(post))
            )
            .is_some()
        );
        let route = q.ordered(
            builder,
            PlotId::new(54),
            Policy::PROJECTED.avoiding(&risk.for_goal(PlotId::new(54))),
        );
        assert_eq!(route.is_some(), feature == Feature::Woods);
    }
}

#[test]
fn military_influence_includes_the_coast_beyond_an_exhausted_raider() {
    let actor = PlayerId::new(1);
    let enemy = PlayerId::new(0);
    for raider in [false, true] {
        let mut state = tactical_board();
        let mut context = SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 50..=53 {
            w.set_terrain(PlotId::new(i), Terrain::Coast, false);
        }
        w.set_leader(enemy, raider.then_some(c6_rules::Leader::Harald));
        spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(49), None);
        spawn_unit(&mut w, enemy, UnitKind::Galley, PlotId::new(50), None);
        crate::visibility::survey_world(&mut w, enemy);
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        w.set_plot_discovered(actor, PlotId::new(54), false);
        let influence = SpatialQueries::new(w.state(), actor).observed_influence();
        assert!(influence[53] > 0);
        assert_eq!(influence[54] > 0, raider);
    }
}

#[test]
fn military_influence_samples_observer_range_before_moving_the_gun() {
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(1);
    for (support, reaches_four) in [(49, true), (52, false)] {
        let mut state = tactical_board();
        let mut context = SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(38), None);
        spawn_unit(&mut w, enemy, UnitKind::Artillery, PlotId::new(50), None);
        spawn_unit(
            &mut w,
            enemy,
            UnitKind::ObservationBalloon,
            PlotId::new(support),
            None,
        );
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        let influence = SpatialQueries::new(w.state(), actor).observed_influence();
        assert!(influence[53] > 0);
        assert_eq!(influence[54] > 0, reaches_four);
    }
}

// Standard 43, 184665 and 209780. Both a lone archer and an archer
// escorting a settler can fire after entering a controlled flat tile.
#[test]
fn ranged_influence_in_control_checks_movement_before_the_lock() {
    let actor = PlayerId::new(0);
    let goal = PlotId::new(53);
    for (feature, escort, influence) in [
        (Feature::None, false, 25),
        (Feature::None, true, 25),
        (Feature::Woods, false, 0),
        (Feature::Woods, true, 0),
    ] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 0..108 {
            if !(49..=53).contains(&i) && i != 63 {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_feature(PlotId::new(51), feature);
        spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(49), None);
        spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(63), None);
        let enemy = PlayerId::new(1);
        let origin = PlotId::new(50);
        let archer = spawn_unit(&mut w, enemy, UnitKind::Archer, origin, None);
        if escort {
            let settler = spawn_unit(&mut w, enemy, UnitKind::Settler, origin, None);
            w.link_escort(archer, settler);
        }
        crate::visibility::survey_world(&mut w, actor);
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        assert_eq!(q.observed_influence()[goal.index()], influence);
        assert_eq!(q.civilian_danger().levels[goal.index()] > 0, influence > 0);
    }
}

#[test]
fn attacking_an_unguarded_encampment_from_a_friendly_stack_restores_the_previous_stop() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [actor, enemy] = [0, 2].map(PlayerId::new);
    let [start, stack, destination, center] = [50, 51, 52, 54].map(PlotId::new);
    let founder = spawn_unit(&mut w, enemy, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, enemy, founder, center, String::new());
    w.claim_plot_for_city(city, destination);
    crate::economy::complete_item(
        &mut w,
        city,
        crate::state::ProductionItem::District {
            kind: DistrictKind::Encampment,
            plot: destination,
        },
    );
    w.set_war(actor, enemy, true);
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(48), None);
    spawn_unit(&mut w, actor, UnitKind::Warrior, stack, None);
    let unit = spawn_unit(&mut w, actor, UnitKind::Horseman, start, None);
    crate::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        actor,
        Command::Movement(MovementOrder::AttackMove { unit, destination }),
    )
    .unwrap();
    let attacker = sim.state().units().get(unit).unwrap();
    assert_eq!(attacker.attacks_remaining, 0);
    assert_eq!(attacker.plot, start);
}

// Windows 71, turn 27. The Slinger has five melee strength and a
// five-point wound penalty. Both sides still roll damage.
#[test]
fn melee_against_a_wounded_slinger_at_zero_strength_rolls_twice() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let target = PlotId::new(52);
    let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(51), None);
    let enemy = spawn_unit(&mut w, PlayerId::new(1), UnitKind::Slinger, target, None);
    w.set_unit_hp(enemy, 50);
    crate::visibility::refresh_all(&mut w);
    let plan = crate::combat::prepare_unit_attack(
        w.state(),
        actor,
        unit,
        c6_rules::AttackMode::Melee,
        target,
    )
    .unwrap();
    assert_eq!(
        crate::combat::forecast_attack(w.state(), plan).defender_strength,
        0
    );
    let before = w.state().rng().gameplay.call_count();
    crate::combat::apply_unit_attack(&mut w, plan);
    assert_eq!(w.state().rng().gameplay.call_count() - before, 2);
}

// Standard seed 43, 68240. A warrior shares its origin with a newly
// trained slinger. It must find a legal attack position before striking.
#[test]
fn attack_move_leaves_a_crowded_origin_before_melee() {
    for stacked in [false, true] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        for (owner, plot) in [(actor, 48), (PlayerId::new(2), 11)] {
            spawn_unit(&mut w, owner, UnitKind::Settler, PlotId::new(plot), None);
        }
        let [start, destination, flank] = [51, 52, 63].map(PlotId::new);
        w.set_terrain(PlotId::new(39), Terrain::Mountain, false);
        let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, start, None);
        if stacked {
            spawn_unit(&mut w, actor, UnitKind::Slinger, start, None);
        }
        let enemy = spawn_unit(
            &mut w,
            PlayerId::new(1),
            UnitKind::Horseman,
            destination,
            None,
        );
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        let route = q.ordered(unit, destination, Policy::PREVIEW).unwrap();
        assert_eq!(route[0].plot, if stacked { flank } else { destination });
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(
            actor,
            Command::Movement(MovementOrder::AttackMove { unit, destination }),
        )
        .unwrap();
        let warrior = sim.state().units().get(unit).unwrap();
        assert_eq!(warrior.plot, if stacked { flank } else { start });
        assert_eq!(warrior.attacks_remaining, 0);
        assert!(sim.state().units().get(enemy).unwrap().hp < 100);
    }
}

#[test]
fn an_intact_encampment_shelters_a_prophet_from_archer_fire() {
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(1);
    let [center, start, post, woods, archer] = [50, 51, 52, 53, 54].map(PlotId::new);
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, actor, settler, center, String::new());
    w.claim_plot_for_city(city, post);
    w.set_terrain(post, Terrain::Grassland, true);
    w.set_feature(woods, Feature::Woods);
    crate::economy::complete_item(
        &mut w,
        city,
        crate::state::ProductionItem::District {
            kind: DistrictKind::Encampment,
            plot: post,
        },
    );
    let district = w.state().board().district(post).unwrap();
    let prophet = spawn_unit(&mut w, actor, UnitKind::GreatProphet, start, None);
    spawn_unit(&mut w, enemy, UnitKind::Archer, archer, None);
    spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(55), None);
    for pillaged in [false, true] {
        w.set_district_pillaged(district, pillaged);
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        let danger = q.civilian_danger();
        assert_eq!(danger.levels[post.index()] > 0, pillaged);
        assert_eq!(
            q.ordered(
                prophet,
                post,
                Policy::PROJECTED.avoiding(&danger.for_goal(post))
            )
            .is_some_and(|path| path.last().is_some_and(|step| step.turn == 0)),
            !pillaged
        );
    }
}

// Standard seed 44, 142440. The archer threatens the hill across
// rough terrain despite having no route onto it this turn.
#[test]
fn projected_builder_avoids_an_unguarded_hill_in_archer_range() {
    for guarded in [false, true] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        let hill = PlotId::new(52);
        for i in 0..108 {
            if !(51..=55).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_terrain(hill, Terrain::Grassland, true);
        w.set_feature(PlotId::new(53), Feature::Woods);
        let builder = spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(51), None);
        w.set_unit_movement(builder, Mp::from_whole(2));
        w.set_unit_movement_start(builder, w.unit(builder).movement);
        if guarded {
            spawn_unit(&mut w, actor, UnitKind::Warrior, hill, None);
        }
        spawn_unit(
            &mut w,
            PlayerId::new(1),
            UnitKind::Archer,
            PlotId::new(54),
            None,
        );
        spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(55), None);
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        assert_eq!(q.capture_risk()[hill.index()], 0);
        let risk = q.civilian_danger();
        assert_eq!(
            q.ordered(
                builder,
                hill,
                Policy::PROJECTED.avoiding(&risk.for_goal(hill))
            )
            .is_some(),
            guarded
        );
        // Standard 46, 174598. Even a guarded hill exposed to archer
        // fire is unsafe as an overnight stop on a longer route.
        assert!(
            q.ordered(
                builder,
                PlotId::new(53),
                Policy::PROJECTED.avoiding(&risk.for_goal(PlotId::new(53)))
            )
            .is_none()
        );
    }
}

// Vary only health and orders. Standard 45 distinguishes 16 HP
// (103916) and 31 HP (126293), while Standard 46 (56439) still
// treats a moving warrior at 42 HP as a threat.
#[test]
fn civilian_capture_risk_distinguishes_a_withdrawal_from_an_attack() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let stop = PlotId::new(52);
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(51), None);
    let enemy = spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Warrior,
        PlotId::new(53),
        None,
    );
    crate::visibility::refresh_all(&mut w);
    let order = |allow_attack| {
        crate::state::UnitOrders::active(crate::state::UnitOperation::MoveTo {
            destination: PlotId::new(56),
            mode: if allow_attack {
                crate::state::MoveMode::Attack
            } else {
                crate::state::MoveMode::Ordinary
            },
        })
    };
    for (hp, activity, threatens) in [
        (16, crate::state::UnitOrders::IDLE, true),
        (16, order(false), false),
        (16, order(true), true),
        (31, order(false), true),
        (42, order(false), true),
    ] {
        w.set_unit_hp(enemy, hp);
        w.set_unit_orders(enemy, activity);
        let mut q = SpatialQueries::new(w.state(), actor);
        assert!(q.observed_influence()[stop.index()] > 0);
        assert_eq!(q.capture_risk()[stop.index()] > 0, threatens);
    }
}

// Standard 46, 102046. The scout is moving away, but the builder
// still avoids the adjacent hill on its first step.
#[test]
fn wounded_explorer_on_the_move_still_threatens_a_builder() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let hill = PlotId::new(52);
    w.set_terrain(hill, Terrain::Grassland, true);
    let builder = spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(51), None);
    let scout = spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Scout,
        PlotId::new(53),
        None,
    );
    w.set_unit_hp(scout, 13);
    w.set_unit_orders(
        scout,
        crate::state::UnitOrders::active(crate::state::UnitOperation::MoveTo {
            destination: PlotId::new(56),
            mode: crate::state::MoveMode::Ordinary,
        }),
    );
    spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(54), None);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    let risk = q.capture_risk();
    assert!(risk[hill.index()] > 0);
    let risk = q.civilian_danger();
    let detour = q
        .ordered(
            builder,
            hill,
            Policy::PROJECTED.avoiding(&risk.for_goal(hill)),
        )
        .unwrap();
    assert_ne!(detour[0].plot, hill);
    assert_eq!(detour.last().unwrap().plot, hill);
}

// Standard 44, 207878. A hostile city founded in fog bridges the river
// for a barbarian scout. A peaceful city there would block the route.
#[test]
fn ordinary_move_prices_crossings_through_a_hostile_city_in_fog() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let start = PlotId::new(51);
    let city = PlotId::new(52);
    let goal = PlotId::new(53);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    w.set_river(start, Direction::East);
    w.set_river(city, Direction::East);
    let scout = spawn_unit(&mut w, actor, UnitKind::Scout, start, None);
    w.set_unit_movement(scout, Mp::from_whole(3));
    w.set_unit_movement_start(scout, w.unit(scout).movement);
    crate::visibility::survey_world(&mut w, actor);
    let owner = PlayerId::new(2);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, owner, settler, city, String::new());
    let player = w.state().players().get(actor).unwrap();
    assert!(player.discovered.contains(city.index()) && !player.visible.contains(city.index()));
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q.ordered(scout, goal, Policy::MOVE).unwrap();
    assert_eq!((path[0].plot, path[0].remaining), (city, Mp::from_whole(2)));
    // The city's control ends the move past it, still on the first turn.
    assert_eq!(
        (path[1].plot, path[1].turn, path[1].remaining),
        (goal, 0, Mp::ZERO)
    );
}

// Standard 42, 144661. A trader has connected two previously surveyed
// plots. The warrior's route gets the road discount in fog.
#[test]
fn routes_price_roads_built_in_fog() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let middle = PlotId::new(52);
    let goal = PlotId::new(53);
    w.set_feature(goal, Feature::Marsh);
    let warrior = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(51), None);
    w.set_unit_movement(warrior, Mp::from_whole(2));
    w.set_unit_movement_start(warrior, w.unit(warrior).movement);
    crate::visibility::refresh_all(&mut w);
    for p in [middle, goal] {
        assert!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .discovered
                .contains(p.index())
        );
        w.set_plot_visible(actor, p, false);
    }
    for p in [middle, goal] {
        w.set_route(p, c6_core::RouteTier::Ancient);
    }
    let mut q = SpatialQueries::new(w.state(), actor);
    for path in [
        q.ordered(warrior, goal, Policy::MOVE).unwrap().to_vec(),
        q.ordered(warrior, goal, Policy::ATTACK).unwrap().to_vec(),
    ] {
        assert_eq!(
            (path[0].plot, path[1].plot, path[1].turn),
            (middle, goal, 0)
        );
    }
}

// Standard seed 45, 179187. Ordered movement does not reapply the
// chariot's clear-terrain bonus at projected turn boundaries.
#[test]
fn chariot_orders_preserve_the_start_bonus_only_on_the_current_leg() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let chariot = spawn_unit(&mut w, actor, UnitKind::HeavyChariot, PlotId::new(49), None);
    let refreshed = individual_movement(w.state(), w.state().units().get(chariot).unwrap());
    assert_eq!(refreshed, Mp::from_whole(3));
    w.set_unit_movement(chariot, refreshed);
    w.set_unit_movement_start(chariot, refreshed);
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q
        .ordered(
            chariot,
            PlotId::new(55),
            Policy::KNOWN.avoiding_water(&[0; 108]),
        )
        .unwrap();
    assert_eq!(
        path.iter()
            .map(|a| (a.turn, a.remaining.q8()))
            .collect::<Vec<_>>(),
        [(0, 512), (0, 256), (0, 0), (1, 256), (1, 0), (2, 256)]
    );
}

// Standard 51, 77182. A horse archer can project from the first
// warrior's tile, but cannot pass through it to fire from the second.
#[test]
fn military_influence_crosses_a_neutral_stack_but_does_not_report_it_as_a_stop() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let observer = PlayerId::new(1);
    spawn_unit(&mut w, observer, UnitKind::Scout, PlotId::new(39), None);
    spawn_unit(
        &mut w,
        PlayerId::new(0),
        UnitKind::Warrior,
        PlotId::new(51),
        None,
    );
    spawn_unit(
        &mut w,
        PlayerId::new(2),
        UnitKind::Builder,
        PlotId::new(52),
        None,
    );
    crate::visibility::refresh_all(&mut w);
    let levels = SpatialQueries::new(w.state(), observer).observed_influence();
    assert_eq!(levels[52], 0);
    assert_eq!(levels[53], 20);
}

#[test]
fn ranged_influence_cannot_fire_from_an_unexplored_neutral_city() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [mover, observer, host] = [0, 1, 2].map(PlayerId::new);
    w.set_met(mover, host);
    w.set_open_borders(host, mover, true);
    let city = PlotId::new(52);
    let settler = spawn_unit(&mut w, host, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, host, settler, city, String::new());
    spawn_unit(
        &mut w,
        mover,
        UnitKind::MongolianKeshig,
        PlotId::new(49),
        None,
    );
    spawn_unit(&mut w, observer, UnitKind::Scout, PlotId::new(37), None);
    crate::visibility::refresh_all(&mut w);
    assert!(
        !w.state()
            .players()
            .get(mover)
            .unwrap()
            .discovered
            .contains(city.index())
    );
    let levels = SpatialQueries::new(w.state(), observer).observed_influence();
    assert_eq!(levels[53], 45);
    assert_eq!(levels[54], 0);
}

#[test]
fn ranged_influence_cannot_expand_through_a_defender() {
    let actor = PlayerId::new(0);
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for i in 0..108 {
        if !(51..=54).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    for p in [52, 53] {
        spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(p), None);
    }
    spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::BarbarianHorseArcher,
        PlotId::new(54),
        None,
    );
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.observed_influence()[52] > 0);
    assert_eq!(q.observed_influence()[51], 0);
    assert_eq!(q.civilian_danger().levels[51], 0);
}

// Standard 56, 315001. The horse archer can project from the scout's
// tile, but only if the preceding tile can stage the attack.
#[test]
fn influence_needs_room_to_attack_through_a_defender() {
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(1);
    for blocked in [false, true] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 0..108 {
            if !(51..=55).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        spawn_unit(&mut w, actor, UnitKind::Scout, PlotId::new(53), None);
        if blocked {
            spawn_unit(&mut w, enemy, UnitKind::Scout, PlotId::new(54), None);
        }
        spawn_unit(
            &mut w,
            enemy,
            UnitKind::BarbarianHorseArcher,
            PlotId::new(55),
            None,
        );
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        assert_eq!(q.observed_influence()[52] > 0, !blocked);
    }
}

// Standard 43, 117172. The horse archer has one MP left after
// crossing the marsh. The scout blocks actual movement but not the
// influence projected onto the rainforest behind it.
#[test]
fn ranged_influence_uses_occupied_positions_with_movement_left() {
    let r = stock_rules();
    let horse_archer = r
        .units
        .iter()
        .find(|d| d.key == "barbarian_horse_archer")
        .unwrap()
        .kind;
    let actor = PlayerId::new(0);
    let [start, goal, marsh, enemy] = [51, 52, 53, 54].map(PlotId::new);
    for (kind, escort, influence) in [
        (horse_archer, false, 15),
        (horse_archer, true, 0),
        (UnitKind::Slinger, false, 0),
    ] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 0..108 {
            if !(51..=55).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_feature(goal, Feature::Rainforest);
        w.set_feature(marsh, Feature::Marsh);
        let builder = spawn_unit(&mut w, actor, UnitKind::Builder, start, None);
        w.set_unit_movement(builder, Mp::from_whole(2));
        w.set_unit_movement_start(builder, w.unit(builder).movement);
        spawn_unit(&mut w, actor, UnitKind::Scout, marsh, None);
        let archer = spawn_unit(&mut w, PlayerId::new(1), kind, enemy, None);
        if escort {
            let civilian = spawn_unit(&mut w, PlayerId::new(1), UnitKind::Builder, enemy, None);
            w.link_escort(archer, civilian);
        }
        crate::visibility::refresh_all(&mut w);
        let mut q = SpatialQueries::new(w.state(), actor);
        assert_eq!(q.next_turn_danger()[goal.index()], 0);
        assert_eq!(q.observed_influence()[goal.index()], influence);
        assert_eq!(q.capture_risk()[goal.index()], 0);
        let risk = q.civilian_danger();
        assert_eq!(
            q.ordered(
                builder,
                goal,
                Policy::PROJECTED.avoiding(&risk.for_goal(goal))
            )
            .is_some(),
            influence == 0
        );
        // Standard 43, 124589. A 0x9009 settler also rejects the
        // exposed step. Water-only avoidance still allows this land route.
        assert_eq!(
            q.ordered(builder, goal, Policy::KNOWN.avoiding(&risk.levels))
                .is_some(),
            influence == 0
        );
        assert!(
            q.ordered(builder, goal, Policy::KNOWN.avoiding_water(&risk.levels))
                .is_some()
        );
    }
}

#[test]
fn ocean_access_does_not_replace_a_shallow_embarkation_site() {
    let actor = PlayerId::new(0);
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [from, ocean, shore] = [51, 52, 50].map(PlotId::new);
    w.grant_tech(actor, TechKind::Shipbuilding);
    w.grant_tech(actor, TechKind::Cartography);
    let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, from, None);
    w.set_terrain(ocean, Terrain::Ocean, false);
    assert!(matches!(
        evaluate_step(w.state(), unit, from, ocean, false, false),
        Err(MoveError::CannotEmbark)
    ));
    w.set_terrain(shore, Terrain::Coast, false);
    assert!(evaluate_step(w.state(), unit, from, ocean, false, false).is_ok());
}

// Windows 72, 1417167. Equal embarked and bombard strengths allow
// projecting through an unseen hostile district.
#[test]
fn embarked_catapult_uses_current_era_defense_for_district_entry() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let coast = PlotId::new(52);
    w.set_terrain(coast, Terrain::Coast, false);
    let unit = spawn_unit(&mut w, actor, UnitKind::Catapult, coast, None);
    w.set_unit_embarked(unit, true);
    for (era, ranged) in [
        (c6_rules::Era::Renaissance, true),
        (c6_rules::Era::Industrial, false),
    ] {
        w.set_era(actor, era);
        let member = profile::Member::resolve(w.state(), w.unit(unit)).unwrap();
        assert_eq!(member.ranged_dominant, ranged);
    }
}

#[test]
fn embarked_builder_leaves_claimed_water_without_a_landing_surcharge() {
    // Standard 47, 134039 and 51, 179496. Compare the unclaimed
    // departure in Standard 48, 229095.
    let actor = PlayerId::new(0);
    let [home, start, coast, land] = [49, 51, 52, 53].map(PlotId::new);
    for claimed in [false, true] {
        let mut state = tactical_board();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        // Isolate the sea lane so an early landing cannot detour around it.
        for p in w.state().board().geometry().neighbors_raw(start) {
            if p != coast {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        w.set_terrain(start, Terrain::Coast, false);
        w.set_terrain(coast, Terrain::Coast, false);
        let settler = spawn_unit(&mut w, actor, UnitKind::Settler, home, None);
        let city = crate::lifecycle::apply_found_city(&mut w, actor, settler, home, String::new());
        if claimed {
            w.claim_plot_for_city(city, coast);
        }
        w.grant_tech(actor, TechKind::Sailing);
        let unit = spawn_unit(&mut w, actor, UnitKind::Builder, start, None);
        w.set_unit_embarked(unit, true);
        crate::visibility::refresh_all(&mut w);
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(
            actor,
            Command::Movement(MovementOrder::ProjectedMove {
                unit,
                destination: land,
                known_only: false,
                avoid_land_danger: true,
                avoid_hostile: false,
            }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        if claimed {
            assert_eq!((u.plot, u.movement, u.embarked), (land, Mp::ZERO, false));
        } else {
            assert_eq!((u.plot, u.movement, u.embarked), (coast, Mp::ONE, true));
            let landing = evaluate_step(sim.state(), unit, coast, land, u.embarked, false).unwrap();
            assert_eq!(landing.cost, Mp::from_whole(3));
        }
    }
}

// Standard 43, 207707 and 207717. An archer escorts the captured
// settler beside a hostile city. No defender can enter the wooded hill.
#[test]
fn civilian_route_avoids_the_exposed_side_of_a_visible_unwalled_city() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    let [start, hill, city] = [63, 52, 64].map(PlotId::new);
    for p in w.state().board().geometry().neighbors_raw(start) {
        if p != city && p != hill {
            w.set_terrain(p, Terrain::Mountain, false);
        }
    }
    w.set_terrain(hill, Terrain::Grassland, true);
    w.set_feature(hill, Feature::Woods);
    let founder = spawn_unit(&mut w, owner, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, owner, founder, city, String::new());
    let settler = spawn_unit(&mut w, actor, UnitKind::Settler, start, None);
    let archer = spawn_unit(&mut w, actor, UnitKind::Archer, start, None);
    w.link_escort(archer, settler);
    crate::visibility::refresh_all(&mut w);
    assert!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(city.index())
    );
    for visible in [true, false] {
        if !visible {
            w.set_plot_visible(actor, city, false);
        }
        let mut q = SpatialQueries::new(w.state(), actor);
        assert_eq!(q.capture_risk()[hill.index()], 0);
        let risk = q.civilian_danger();
        let exposure = risk.for_goal(hill);
        assert_eq!(exposure[hill.index()] > 0, visible);
        for unit in [settler, archer] {
            assert_eq!(
                q.ordered(unit, hill, Policy::KNOWN.avoiding(&exposure))
                    .is_none(),
                visible
            );
            assert!(
                q.ordered(unit, hill, Policy::KNOWN.avoiding_water(&exposure))
                    .is_some()
            );
        }
    }
}

// Standard 45, 285351. An escort and a horseman still waiting for
// Enter Formation both guard slower civilian captives.
#[test]
fn a_captors_personal_moves_do_not_extend_the_captives_reach() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(1);
    let [start, near, far] = [50, 52, 53].map(PlotId::new);
    spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(49), None);
    spawn_unit(&mut w, actor, UnitKind::Builder, PlotId::new(54), None);
    let guard = spawn_unit(&mut w, enemy, UnitKind::Horseman, start, None);
    let captive = spawn_unit(&mut w, enemy, UnitKind::Builder, start, None);
    crate::visibility::refresh_all(&mut w);
    let check = |s: &GameState, reaches_far| {
        let mut q = SpatialQueries::new(s, actor);
        let risk = q.capture_risk();
        assert!(risk[near.index()] > 0);
        assert_eq!(risk[far.index()] > 0, reaches_far);
    };
    check(w.state(), true);
    w.record_barbarian_capture(captive, guard);
    check(w.state(), false);
    w.link_escort(guard, captive);
    check(w.state(), false);
}

#[test]
fn a_visible_unfinished_wonder_exposes_adjacent_civilian_stops() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    let [start, goal, plot, center] = [50, 51, 52, 53].map(PlotId::new);
    let founder = spawn_unit(&mut w, owner, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, owner, founder, center, String::new());
    w.place_wonder_site(crate::state::WonderSite {
        plot,
        city,
        kind: c6_core::WonderKind::Oracle,
        connections: [None; 2],
    });
    let builder = spawn_unit(&mut w, actor, UnitKind::Builder, start, None);
    crate::visibility::refresh_all(&mut w);
    for visible in [true, false] {
        if !visible {
            w.set_plot_visible(actor, plot, false);
        }
        let mut q = SpatialQueries::new(w.state(), actor);
        let risk = q.civilian_danger();
        assert_eq!(risk.levels[goal.index()], u16::from(visible));
        assert_eq!(risk.levels[start.index()], 0);
        assert_eq!(q.observed_influence()[goal.index()], u16::from(visible));
        let path = q
            .ordered(
                builder,
                goal,
                Policy::PROJECTED.avoiding(&risk.for_goal(goal)),
            )
            .unwrap();
        assert_eq!(path.last().unwrap().turn > 0, visible);
    }
}

// Windows 55, 502089. Another player's missionary entered the target
// earlier that turn. It is outside the moving missionary's sight.
#[test]
fn projected_missionary_cannot_target_a_foreign_missionary_in_fog() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let other = PlayerId::new(2);
    spawn_unit(&mut w, actor, UnitKind::Settler, PlotId::new(48), None);
    spawn_unit(&mut w, other, UnitKind::Settler, PlotId::new(11), None);
    let start = PlotId::new(49);
    let destination = PlotId::new(56);
    let unit = spawn_unit(&mut w, actor, UnitKind::Missionary, start, None);
    spawn_unit(&mut w, other, UnitKind::Missionary, destination, None);
    w.set_unit_movement(unit, Mp::from_whole(4));
    w.set_unit_movement_start(unit, Mp::from_whole(4));
    crate::visibility::survey_world(&mut w, actor);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        actor,
        Command::Movement(MovementOrder::ProjectedMove {
            unit,
            destination,
            known_only: false,
            avoid_land_danger: true,
            avoid_hostile: false,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(unit).unwrap().plot, start);
}

#[test]
fn unfinished_district_cancels_free_landing_from_a_completed_harbor() {
    use crate::state::{ProductionItem, ProductionOrder, QueuePlacement};
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let [center, harbor, land] = [51, 52, 53].map(PlotId::new);
    w.set_terrain(harbor, Terrain::Coast, false);
    w.grant_tech(owner, TechKind::Shipbuilding);
    w.grant_tech(owner, TechKind::Apprenticeship);
    let founder = spawn_unit(&mut w, owner, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, owner, founder, center, String::new());
    w.claim_plot_for_city(city, land);
    crate::economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Harbor,
            plot: harbor,
        },
    );
    let unit = spawn_unit(&mut w, owner, UnitKind::GreatMerchant, center, None);
    w.set_city_population(city, 5);
    let price = |s: &GameState| {
        let u = s.units().get(unit).unwrap();
        let member = profile::Member::resolve(s, u).unwrap();
        let edge = movement_edge(
            s,
            u,
            harbor,
            land,
            Direction::East as usize,
            Default::default(),
        );
        member.step(edge, true, false).unwrap().cost
    };
    assert_eq!(price(w.state()), Mp::ONE);
    crate::economy::queue::place_request(
        &mut w,
        city,
        ProductionOrder {
            item: ProductionItem::District {
                kind: DistrictKind::IndustrialZone,
                plot: land,
            },
            progress: 0,
            fraction: 0,
            cost: 100,
        },
        QueuePlacement::Exclusive,
        None,
    );
    let district = w.state().board().district(land).unwrap();
    assert!(!w.state().districts().get(district).unwrap().completed);
    assert_eq!(price(w.state()), Mp::from_whole(3));
}

// Windows 52, 1132774. The destination district overwrites the city's free embark.
#[test]
fn embarking_from_a_city_onto_a_water_wonder_costs_three_moves() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let [center, plot] = [51, 52].map(PlotId::new);
    w.set_terrain(plot, Terrain::Coast, false);
    w.grant_tech(owner, TechKind::Shipbuilding);
    let founder = spawn_unit(&mut w, owner, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, owner, founder, center, String::new());
    let unit = spawn_unit(&mut w, owner, UnitKind::Apostle, center, None);
    let price = |s: &GameState| {
        prepare_directed_step(s, owner, unit, plot, false)
            .unwrap()
            .cost
    };
    assert_eq!(price(w.state()), Mp::ONE);
    w.place_wonder_site(crate::state::WonderSite {
        plot,
        city,
        kind: c6_core::WonderKind::Colossus,
        connections: [None; 2],
    });
    assert_eq!(price(w.state()), Mp::from_whole(3));
}

#[test]
fn approaching_the_target_city_waives_the_control_cost_but_still_locks_movement() {
    use crate::state::{MoveMode, UnitOperation, UnitOrders};
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [me, foe] = [0, 2].map(PlayerId::new);
    let [from, to, goal] = [51, 52, 53].map(PlotId::new);
    let settler = spawn_unit(&mut w, foe, UnitKind::Settler, goal, None);
    crate::lifecycle::apply_found_city(&mut w, foe, settler, goal, String::new());
    w.set_war(me, foe, true);
    let general = spawn_unit(&mut w, me, UnitKind::GreatGeneral, from, None);
    w.set_unit_movement(general, Mp::from_whole(4));
    crate::visibility::refresh_all(&mut w);
    w.set_plot_discovered(me, goal, false);
    w.set_plot_visible(me, goal, false);
    let mut q = SpatialQueries::new(w.state(), me);
    let path = q.ordered(general, goal, Policy::PROJECTED).unwrap();
    assert_eq!((path[0].plot, path[0].remaining), (to, Mp::from_whole(3)));
    for (destination, cost) in [(goal, Mp::ONE), (to, Mp::from_whole(4))] {
        w.set_unit_orders(
            general,
            UnitOrders::active(UnitOperation::MoveTo {
                destination,
                mode: MoveMode::Ordinary,
            }),
        );
        let step = prepare_step(w.state(), me, general, to).unwrap();
        assert!(step.triggers_zoc);
        assert_eq!(step.cost, cost);
    }
}

// Windows 53, 1243411. The eastern tunnel approach crosses a river,
// while entering the same tunnel from the southeast avoids it.
#[test]
fn portal_cost_includes_the_directional_river_crossing() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let [from, to, south] = [51, 53, 39].map(PlotId::new);
    w.set_river(from, Direction::East);
    let unit = spawn_unit(&mut w, actor, UnitKind::Apostle, from, None);
    let u = w.unit(unit);
    let member = profile::Member::resolve(w.state(), u).unwrap();
    for (origin, cost) in [(from, 5), (south, 3)] {
        let edge = movement_edge(w.state(), u, origin, to, 6, Default::default());
        assert_eq!(
            member.step(edge, false, true).unwrap().cost,
            Mp::from_whole(cost)
        );
    }
}

// Windows 55, 1698966 and 1699080.
#[test]
fn a_stranded_scout_can_cross_submerged_land_but_cannot_disembark() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [land, from, sunken] = [50, 51, 52].map(PlotId::new);
    let scout = spawn_unit(&mut w, PlayerId::new(1), UnitKind::Scout, from, None);
    for p in [from, sunken] {
        w.set_lowland(p, crate::state::climate::Lowland::OneMeter);
        w.submerge_lowland(p);
        w.set_terrain(p, Terrain::Coast, false);
    }
    let step = |to| evaluate_step(w.state(), scout, from, to, false, false);
    assert!(matches!(step(land), Err(MoveError::CannotEmbark)));
    assert!(!step(sunken).unwrap().next_embarked);
}

// Windows 52, 1616819 and 1619920. SubmergeTile refreshes the plot
// domain while the tile is still land, before setting coast terrain.
#[test]
fn submerged_land_retains_its_domain_until_annexed() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let [home, start, coast] = [49, 51, 52].map(PlotId::new);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, home, None);
    let city = crate::lifecycle::apply_found_city(&mut w, owner, settler, home, String::new());
    w.grant_tech(owner, TechKind::Shipbuilding);
    let unit = spawn_unit(&mut w, owner, UnitKind::AtCrew, start, None);
    w.set_lowland(coast, crate::state::climate::Lowland::OneMeter);
    w.submerge_lowland(coast);
    w.set_terrain(coast, Terrain::Coast, false);
    let step = |s: &GameState| prepare_directed_step(s, owner, unit, coast, false).unwrap();
    let before = step(w.state());
    assert_eq!(before.cost, Mp::ONE);
    assert!(!before.next_embarked);
    // Windows 53, 1624520. An embarked path crossing this coast
    // still pays for leaving physical water on the following edge.
    w.set_terrain(start, Terrain::Coast, false);
    w.set_unit_embarked(unit, true);
    let actor = w.unit(unit);
    let member = profile::Member::resolve(w.state(), actor).unwrap();
    let landing = movement_edge(
        w.state(),
        actor,
        coast,
        PlotId::new(53),
        Direction::East as usize,
        Default::default(),
    );
    assert_eq!(
        member.step(landing, false, true).unwrap().cost,
        Mp::from_whole(3)
    );
    w.claim_plot_for_city(city, coast);
    assert!(step(w.state()).next_embarked);
}

// Windows 53, 1568064. The path through an Incan portal includes an
// exit outside the Apostle's revealed territory.
#[test]
fn a_projected_tunnel_step_can_reveal_its_exit() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let [from, entrance, exit, to] = [49, 50, 55, 56].map(PlotId::new);
    for i in 50..=55 {
        w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
    }
    for p in [entrance, exit] {
        w.set_improvement(p, c6_core::ImprovementKind::MountainTunnel);
    }
    let id = spawn_unit(&mut w, owner, UnitKind::Apostle, from, None);
    let s = w.state();
    assert!(infrastructure::crossing(s, owner, id, to).is_err());
    let cursor = Cursor::new(s, *w.unit(id)).unwrap();
    assert_eq!(prepare_from(s, &cursor, to, false, true).unwrap().to, to);
}

// Windows 56, 1789301. The rival is a single path edge away only
// after the mountain portal connects both districts.
#[test]
fn an_apostle_can_attack_the_other_end_of_a_tunnel() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let [from, mountain, to] = [51, 52, 53].map(PlotId::new);
    w.set_terrain(mountain, Terrain::Mountain, false);
    let unit = spawn_unit(&mut w, owner, UnitKind::Apostle, from, None);
    let rival = spawn_unit(&mut w, PlayerId::new(2), UnitKind::Apostle, to, None);
    w.set_unit_religion(unit, Some(c6_core::ReligionId::new(0)));
    w.set_unit_religion(rival, Some(c6_core::ReligionId::new(1)));
    w.set_plot_visible(owner, to, true);
    let attack = |s: &GameState| {
        crate::combat::prepare_unit_attack(s, owner, unit, c6_rules::AttackMode::Theological, to)
    };
    assert!(matches!(
        attack(w.state()),
        Err(crate::combat::CombatError::OutOfRange)
    ));
    w.set_improvement(mountain, c6_core::ImprovementKind::MountainTunnel);
    assert!(attack(w.state()).is_ok());
}

// Windows 68, 1997023. The ice around the city melted long after
// founding. Trade still pays the land-to-water transition at the center.
#[test]
fn thawing_the_only_neighboring_water_does_not_open_the_city_to_ships() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let [city, coast] = [51, 52].map(PlotId::new);
    w.set_terrain(coast, Terrain::Coast, false);
    w.set_feature(coast, Feature::Ice);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, owner, settler, city, String::new());
    assert!(!w.board().center_sea_access(city));
    w.set_feature(coast, Feature::None);
    assert!(w.board().is_coastal_land(city));
    assert!(!w.board().center_sea_access(city));
}

// Windows 55, 1993267. The new coast was not present at founding.
#[test]
fn submerging_a_neighbor_does_not_open_the_city_to_ships() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let [city, coast] = [51, 52].map(PlotId::new);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, city, None);
    crate::lifecycle::apply_found_city(&mut w, owner, settler, city, String::new());
    w.set_lowland(coast, crate::state::climate::Lowland::OneMeter);
    w.submerge_lowland(coast);
    w.set_terrain(coast, Terrain::Coast, false);
    assert!(w.board().is_coastal_land(city));
    assert!(!w.board().center_sea_access(city));
}

// Windows 52, 1936707. A parked bomber can be overrun, but the
// helicopter's threat does not extend beyond its tile.
#[test]
fn a_parked_bomber_stops_enemy_movement_influence() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for i in 0..108 {
        if !(51..=53).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let actor = PlayerId::new(0);
    spawn_unit(&mut w, actor, UnitKind::JetBomber, PlotId::new(52), None);
    spawn_unit(
        &mut w,
        PlayerId::new(1),
        UnitKind::Helicopter,
        PlotId::new(53),
        None,
    );
    crate::visibility::survey_world(&mut w, PlayerId::new(1));
    crate::visibility::survey_world(&mut w, actor);
    crate::visibility::refresh_all(&mut w);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.observed_influence()[52] > 0);
    assert_eq!(q.observed_influence()[51], 0);
}

// Windows 53, 1967059 and 1971574. The second Guru keeps the ability attached.
#[test]
fn a_stationary_apostle_retains_guidance_when_the_adjacent_guru_dies() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let apostle = spawn_unit(&mut w, actor, UnitKind::Apostle, PlotId::new(51), None);
    let near = spawn_unit(&mut w, actor, UnitKind::Guru, PlotId::new(52), None);
    let far = spawn_unit(&mut w, actor, UnitKind::Guru, PlotId::new(56), None);
    for id in [near, far] {
        w.add_unit_training(id, c6_rules::training::Training::GuruGuidance);
    }
    assert_eq!(max_movement(w.state(), apostle), Mp::from_whole(5));
    w.remove_unit(near);
    assert_eq!(max_movement(w.state(), apostle), Mp::from_whole(5));
    w.move_unit(apostle, PlotId::new(50));
    assert_eq!(max_movement(w.state(), apostle), Mp::from_whole(4));
}

// Windows 59, 483026. England passes Kongo's Apostle on the way south.
#[test]
fn a_missionary_can_pass_but_not_stop_on_a_foreign_apostle_of_its_faith() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let [start, via, goal] = [49, 50, 51].map(PlotId::new);
    let unit = spawn_unit(&mut w, actor, UnitKind::Missionary, start, None);
    let apostle = spawn_unit(&mut w, PlayerId::new(2), UnitKind::Apostle, via, None);
    for id in [unit, apostle] {
        w.set_unit_religion(id, Some(c6_core::ReligionId::new(0)));
    }
    crate::visibility::survey_world(&mut w, actor);
    w.set_plot_visible(actor, via, true);
    let mut q = SpatialQueries::new(w.state(), actor);
    assert!(q.ordered(unit, via, Policy::PROJECTED).is_none());
    let path = q.ordered(unit, goal, Policy::PROJECTED).unwrap();
    assert_eq!(path[0].plot, via);
    assert!(!path[0].can_stop);
    assert_eq!(path[1].plot, goal);
}

// Windows 58, 1090354. Russia has just declared war on Hungary.
#[test]
fn an_apostle_can_project_a_later_arrival_in_a_hostile_city() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(2);
    let [start, goal] = [49, 56].map(PlotId::new);
    let settler = spawn_unit(&mut w, enemy, UnitKind::Settler, goal, None);
    crate::lifecycle::apply_found_city(&mut w, enemy, settler, goal, String::new());
    w.set_war(actor, enemy, true);
    let apostle = spawn_unit(&mut w, actor, UnitKind::Apostle, start, None);
    crate::visibility::survey_world(&mut w, actor);
    w.set_plot_visible(actor, goal, true);
    let mut q = SpatialQueries::new(w.state(), actor);
    let path = q.ordered(apostle, goal, Policy::PROJECTED).unwrap();
    assert!(path.last().unwrap().turn > 0);
}

#[test]
fn mana_uses_the_land_civilian_tag_for_great_people() {
    let mut state = tactical_board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    w.set_leader(owner, Some(c6_rules::Leader::Kupe));
    for (plot, kind, moves) in [
        (51, UnitKind::GreatProphet, 2),
        (52, UnitKind::GreatEngineer, 2),
        (53, UnitKind::GreatGeneral, 4),
    ] {
        let sea = PlotId::new(plot);
        w.set_terrain(sea, Terrain::Coast, false);
        let id = spawn_unit(&mut w, owner, kind, sea, None);
        w.set_unit_embarked(id, true);
        assert_eq!(max_movement(w.state(), id), Mp::from_whole(moves));
    }
}

// Windows 71, 1259078. The freshly levied Archer's projected attacks
// stop short of an Apostle until its formation syncs at the next refill.
#[test]
fn levy_at_sea_keeps_the_land_formation_until_movement_refreshes() {
    let mut state = tactical_board();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [provider, commander] = [0, 2].map(PlayerId::new);
    let [home, coast, land] = [51, 52, 53].map(PlotId::new);
    w.set_terrain(coast, Terrain::Coast, false);
    let settler = spawn_unit(&mut w, provider, UnitKind::Settler, home, None);
    crate::lifecycle::apply_found_city(&mut w, provider, settler, home, String::new());
    w.grant_tech(commander, TechKind::Shipbuilding);
    let unit = spawn_unit(&mut w, provider, UnitKind::Archer, coast, None);
    w.set_unit_embarked(unit, true);
    let new = ownership::change(&mut w, unit, commander, ownership::Source::Levy).unwrap();
    let prices_shore = |s: &GameState| {
        let u = s.units().get(new).unwrap();
        assert!(u.embarked && u.plot == coast);
        profile::Member::resolve(s, u).unwrap().prices_shore_tiles(
            profile::TileNav::live(s, coast),
            profile::TileNav::live(s, land),
        )
    };
    assert!(prices_shore(w.state()));
    w.begin_unit_turn(new, Mp::from_whole(5), 1, true);
    assert!(!prices_shore(w.state()));
}
