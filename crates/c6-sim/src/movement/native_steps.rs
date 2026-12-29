//! Replay edge-local XP2 movement facts. No external map or save is required.
//! Set CIVVIS_ISOLATED_MOVEMENT to the original JSONL to verify the transcript
//! and feed the actual isolated observations through the same command path.
use super::*;
use crate::{Command, MovementOrder, Simulator, world::spawn_unit};
use c6_core::{Direction, MovementPoints as Mp, UnitKind};
use c6_rules::{Feature, GameSpeed, Terrain, stock_rules};
use c6_state::{Board, DeltaLog, Player, PlayerKind};
use serde_json::Value;

type Hex = (u16, u16);
type Tile = (Terrain, bool, Feature, u8);
type Probe = (UnitKind, Hex, Hex, Tile, Tile, u32, u32);

fn replay(turn: u32, (kind, from, to, a, b, start, end): Probe, bonus: i32) {
    let (r, ids) = stock_rules();
    let mut s = GameState::new_at_speed(
        1,
        1,
        250,
        Board::new(74, 46, true, Terrain::Grassland),
        r.wonders.len(),
        GameSpeed::Online,
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = PlayerId::new(0);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            74 * 46,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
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
        w.player_mut(actor).unwrap().insert_tech(ids.shipbuilding);
    }
    // The isolated run starts with a Settler and has its capital here
    // from turn two. In particular, probe four departs a city.
    let home = w.state().board().geometry().plot_at(52, 9).unwrap();
    let settler = spawn_unit(r, &mut w, actor, ids.settler, home, None);
    if (2..=10).contains(&turn) {
        crate::lifecycle::apply_found_city(r, ids, &mut w, actor, settler, home, String::new());
    }
    let id = spawn_unit(r, &mut w, actor, kind, from, None);
    // Model the recorded +1 all-domain allowance as a direct movement
    // modifier, without importing the rest of Gran Colombia's trait.
    if bonus != 0 {
        w.edit_unit_grants(id, |g| g.sea_movement = bonus);
    }
    w.edit_unit(id, |u| {
        u.embarked = a.0.is_water();
        u.movement = Mp::from_whole(start);
        u.movement_start = u.movement;
    });
    assert_eq!(max_movement(r, w.state(), id), Mp::from_whole(start));
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let at = tactical_reach(r, &s, &mut SimRuntime::rebuild(&s), id, NavView::Actual, 1)
        .iter()
        .copied()
        .find(|p| p.plot == to)
        .unwrap();
    assert_eq!(at.unit_remaining, Some(Mp::from_whole(end)), "turn {turn}");
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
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
        assert_eq!(max_movement(r, sim.state(), id), Mp::from_whole(3));
    }
}

#[test]
fn isolated_movement_20260910() {
    // CIVVIS/data/fixtures/player_transfer/isolated_movement_20260910.jsonl
    // transfer-3386-isolated-20260910, consecutive settled sequences 1..10.
    use Feature::{Floodplains, None, Woods};
    use Terrain::*;
    let i = stock_rules().1;
    let g = (Grassland, false, None, 0);
    let gh = (Grassland, true, None, 0);
    let d = (Desert, false, None, 0);
    let dh = (Desert, true, None, 0);
    let df = (Desert, false, Floodplains, 33);
    let pf = (Plains, false, Floodplains, 61);
    let probes = [
        (i.warrior, (51, 9), (52, 10), g, gh, 2, 0),
        (i.warrior, (52, 10), (52, 11), gh, dh, 2, 0),
        (i.warrior, (52, 11), (53, 12), dh, d, 2, 1),
        (
            i.scout,
            (52, 9),
            (53, 10),
            (Grassland, true, None, 2),
            g,
            3,
            2,
        ),
        (i.scout, (52, 11), (53, 12), dh, d, 3, 2),
        (
            i.scout,
            (52, 13),
            (53, 14),
            dh,
            (Grassland, false, Woods, 0),
            3,
            1,
        ),
        (i.scout, (52, 15), (53, 16), d, d, 3, 2),
        (i.scout, (53, 16), (53, 17), d, df, 3, 2),
        (i.scout, (53, 17), (54, 18), df, pf, 3, 0),
        (
            i.scout,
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
    let ids = stock_rules().1;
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
                    "UNIT_WARRIOR" => ids.warrior,
                    "UNIT_SCOUT" => ids.scout,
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
    let i = stock_rules().1;
    let coast = (Terrain::Coast, false, Feature::None, 0);
    let reef = (Terrain::Coast, false, Feature::Reef, 0);
    let jungle = (Terrain::Plains, false, Feature::Rainforest, 0);
    let plain = (Terrain::Plains, false, Feature::None, 0);
    replay(53, (i.scout, (28, 21), (29, 21), jungle, coast, 4, 0), 1); // 196608
    replay(68, (i.archer, (9, 14), (8, 14), coast, reef, 3, 2), 1); // 1048585
    replay(139, (i.horseman, (13, 16), (12, 16), plain, reef, 5, 0), 1); // 3080197
}

#[test]
fn galley_with_one_move_can_return_onto_a_reef_in_a_swap() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(8, 6, false, Terrain::Coast),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        48,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let reef = PlotId::new(18);
    w.set_feature(reef, Feature::Reef);
    let first = spawn_unit(r, &mut w, actor, i.galley, reef, None);
    let second = spawn_unit(r, &mut w, actor, i.galley, PlotId::new(19), None);
    w.edit_unit(second, |u| {
        u.movement = Mp::ONE;
        u.has_moved = true;
    });
    let steps = prepare_swap(r, &s, &SimRuntime::rebuild(&s), actor, first, second).unwrap();
    assert_eq!((steps[1].to, steps[1].cost), (reef, Mp::ONE));
}

// Standard turn 4, event 6070. Brussels spots a barbarian one step
// before the requested tile and still reaches its destination.
#[test]
fn city_state_warrior_continues_past_first_sight_of_an_enemy() {
    let (rules, ids) = stock_rules();
    let mut state = GameState::new_at_speed(
        42,
        42,
        500,
        Board::new(12, 9, false, Terrain::Grassland),
        rules.wonders.len(),
        GameSpeed::Standard,
    );
    let mut log = DeltaLog::new();
    let mut world = state.world_mut(&mut log);
    for role in [
        PlayerKind::CityState,
        PlayerKind::Barbarian,
        PlayerKind::Major,
    ] {
        world.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            role,
            108,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        ));
    }
    let actor = PlayerId::new(0);
    let barb = PlayerId::new(1);
    let home = PlotId::new(48);
    let settler = spawn_unit(rules, &mut world, actor, ids.settler, home, None);
    crate::lifecycle::apply_found_city(rules, ids, &mut world, actor, settler, home, String::new());
    spawn_unit(
        rules,
        &mut world,
        PlayerId::new(2),
        ids.settler,
        PlotId::new(11),
        None,
    );
    let start = PlotId::new(51);
    let destination = PlotId::new(53);
    let enemy = PlotId::new(54);
    let unit = spawn_unit(rules, &mut world, actor, ids.warrior, start, None);
    world.edit_unit(unit, |u| {
        u.movement = Mp::from_whole(2);
        u.movement_start = u.movement;
    });
    spawn_unit(rules, &mut world, barb, ids.warrior, enemy, None);
    let mut rt = SimRuntime::rebuild(world.state());
    crate::visibility::refresh_all(rules, &mut world, &mut rt);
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
        report.events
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

// Standard 43386. The route preview cannot see a scout in fog, but
// executing the builder's non-attacking order fails before the first step.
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
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    spawn_unit(r, &mut w, actor, ids.settler, PlotId::new(48), None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(2),
        ids.settler,
        PlotId::new(11),
        None,
    );
    let start = PlotId::new(50);
    let destination = PlotId::new(56);
    let (mover, blocker) = if attack {
        (ids.warrior, ids.settler)
    } else {
        (ids.builder, ids.scout)
    };
    let unit = spawn_unit(r, &mut w, actor, mover, start, None);
    spawn_unit(r, &mut w, PlayerId::new(1), blocker, destination, None);
    if !attack {
        crate::visibility::survey_world(r, &mut w, actor);
    }
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.discovered.contains(destination.index()), !attack);
    assert!(!p.visible.contains(destination.index()));
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert!(q.ordered_route(unit, destination).is_some());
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
    let (r, ids) = stock_rules();
    let mut state = GameState::new_at_speed(
        42,
        42,
        500,
        Board::new(12, 9, false, Terrain::Grassland),
        r.wonders.len(),
        GameSpeed::Standard,
    );
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for role in [PlayerKind::Major, PlayerKind::Barbarian, PlayerKind::Major] {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            role,
            108,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
    }
    state
}

// Standard seed 45, 74147. The only route to the frontier passes
// through a friendly stack on the second turn and then a defender.
#[test]
fn tactical_order_can_reach_but_not_traverse_unexplored_terrain() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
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
    let warrior = spawn_unit(r, &mut w, actor, ids.warrior, PlotId::new(49), None);
    spawn_unit(r, &mut w, actor, ids.warrior, stack, None);
    spawn_unit(r, &mut w, PlayerId::new(1), ids.warrior, defender, None);
    crate::visibility::survey_world(r, &mut w, actor);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |s, _, _| {
        s.discovered.remove(goal.index());
        s.visible.remove(goal.index());
    });
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let exposure = (&[0; 108][..], true);
    assert!(
        q.projected_route(warrior, goal, Some(exposure), &[])
            .is_none()
    );
    let path = q.known_move_to(warrior, goal, Some(exposure)).unwrap();
    assert_eq!((path[1].plot, path[1].turn), (stack, 1));
    assert_eq!(path[2].plot, defender);
    assert_eq!(path[3].plot, goal);
    assert!(
        q.known_move_to(warrior, PlotId::new(54), Some(exposure))
            .is_none()
    );
}

// Standard seed 43, event 25060. A peaceful stack out of sight
// makes a future stop costly on an issued order, but the planner's
// observed preview must still see an empty straight route.
#[test]
fn known_move_prices_peaceful_stacks_in_fog_only_on_issue() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let occupied = PlotId::new(53);
    let goal = PlotId::new(55);
    let warrior = spawn_unit(r, &mut w, actor, ids.warrior, PlotId::new(49), None);
    w.edit_unit(warrior, |u| {
        u.movement = Mp::from_whole(2);
        u.movement_start = u.movement;
    });
    spawn_unit(r, &mut w, PlayerId::new(2), ids.warrior, occupied, None);
    crate::visibility::survey_world(r, &mut w, actor);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let player = w.state().players().get(actor).unwrap();
    assert!(
        player.discovered.contains(occupied.index()) && !player.visible.contains(occupied.index())
    );
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let exposure = (&[0; 108][..], true);
    let stops_on_stack = |path: &[Arrival]| {
        path.iter()
            .any(|a| a.plot == occupied && a.remaining.is_zero())
    };
    assert!(stops_on_stack(
        q.projected_route(warrior, goal, Some(exposure), &[])
            .unwrap()
    ));
    assert!(!stops_on_stack(
        q.known_move_to(warrior, goal, Some(exposure)).unwrap()
    ));
    assert!(stops_on_stack(
        q.projected_route(warrior, goal, Some(exposure), &[])
            .unwrap()
    ));
    // Seed 46, action 141407. Projected moves also price stops on
    // peaceful units in fog without exposing them to previews.
    assert!(stops_on_stack(q.projected_move_to(warrior, goal).unwrap()));
    assert!(!stops_on_stack(q.projected_leg(warrior, goal).unwrap()));
    // Seed 44, action 103307. Only the issued exploration order
    // pays for ending a turn on a remembered tile with a hidden unit.
    assert!(stops_on_stack(
        q.exploration_route(warrior, goal, false, false).unwrap()
    ));
    assert!(!stops_on_stack(
        q.exploration_leg(warrior, goal, false).unwrap()
    ));
    assert!(stops_on_stack(
        q.exploration_route(warrior, goal, false, false).unwrap()
    ));
    // Seed 45, action 58378. The ordinary MoveTo order also avoids
    // ending its turn on the unseen stack, unlike its route preview.
    assert!(stops_on_stack(q.ordered_route(warrior, goal).unwrap()));
    let unit = w.state().units().get(warrior).unwrap();
    assert!(!stops_on_stack(
        search::move_to(r, w.state(), &mut rt, unit, goal).unwrap()
    ));
}

// Standard 42, 382963. The scout last saw an empty tile where another
// major has since founded a city. Open borders do not grant city entry.
#[test]
fn issued_exploration_cannot_cross_a_new_peaceful_city_in_fog() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let host = PlayerId::new(2);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    w.set_met(actor, host);
    w.set_open_borders(host, actor, true);
    let scout = spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(49), None);
    crate::visibility::survey_world(r, &mut w, actor);
    let city = PlotId::new(55);
    let settler = spawn_unit(r, &mut w, host, ids.settler, city, None);
    crate::lifecycle::apply_found_city(r, ids, &mut w, host, settler, city, String::new());
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let player = w.state().players().get(actor).unwrap();
    assert!(player.discovered.contains(city.index()) && !player.visible.contains(city.index()));
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let goal = PlotId::new(58);
    assert!(q.exploration_route(scout, goal, false, false).is_some());
    assert!(q.exploration_leg(scout, goal, false).is_none());
    assert!(q.exploration_route(scout, goal, false, false).is_some());
}

// Standard 55583. The only land crossing passes through a city in fog.
// A scout can plan to cross it, but must check again on seeing the city.
#[test]
fn exploration_can_plan_through_a_city_out_of_sight() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let city = PlotId::new(55);
    let settler = spawn_unit(r, &mut w, owner, ids.settler, city, None);
    crate::lifecycle::apply_found_city(r, ids, &mut w, owner, settler, city, String::new());
    let builder = spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(50), None);
    let archer = spawn_unit(r, &mut w, actor, ids.archer, PlotId::new(50), None);
    w.link_escort(archer, builder);
    for id in [archer, builder] {
        w.edit_unit(id, |u| {
            u.movement = Mp::from_whole(2);
            u.movement_start = u.movement;
        });
    }
    let scout = spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(49), None);
    w.edit_unit(scout, |u| {
        u.movement = Mp::from_whole(3);
        u.movement_start = u.movement;
    });
    crate::visibility::survey_world(r, &mut w, actor);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let player = w.state().players().get(actor).unwrap();
    assert!(player.discovered.contains(city.index()) && !player.visible.contains(city.index()));
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let goal = PlotId::new(58);
    let path = q.exploration_route(scout, goal, false, false).unwrap();
    assert!(path.iter().any(|a| a.plot == city && a.turn > 0));
    assert!(
        q.ordered_route(scout, goal)
            .unwrap()
            .iter()
            .any(|a| a.plot == city)
    );
    assert!(q.ordered_route(scout, city).is_none());

    // Standard seed 44, 131934. A ranged escort prevents the builder's
    // 0x9001 order from projecting a path through a hostile city in fog.
    let exposure = (&[0; 108][..], true);
    assert!(q.known_move_to(scout, goal, Some(exposure)).is_some());
    assert!(
        q.projected_route(builder, goal, Some(exposure), &[])
            .is_some()
    );
    assert!(q.known_move_to(builder, goal, Some(exposure)).is_none());
    assert!(
        q.projected_route(builder, goal, Some(exposure), &[])
            .is_some()
    );

    // Standard 45, 204042. With no escort and no flags, a slinger
    // still has to go around the city. The scout may plan through it.
    let scout = w.state().units().get(scout).unwrap();
    assert!(search::move_to(r, w.state(), &mut rt, scout, goal).is_some());
    let slinger = spawn_unit(r, &mut w, actor, ids.slinger, PlotId::new(51), None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    assert!(
        !w.state()
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(city.index())
    );
    let slinger = w.state().units().get(slinger).unwrap();
    assert!(search::move_to(r, w.state(), &mut rt, slinger, goal).is_none());
}

fn projected_enemy_goal(visible: bool, known_only: bool) {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    spawn_unit(r, &mut w, actor, ids.settler, PlotId::new(48), None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(2),
        ids.settler,
        PlotId::new(11),
        None,
    );
    let start = PlotId::new(51);
    let destination = PlotId::new(53);
    w.set_terrain(PlotId::new(52), Terrain::Grassland, true);
    let unit = spawn_unit(r, &mut w, actor, ids.warrior, start, None);
    w.edit_unit(unit, |u| {
        u.movement = Mp::from_whole(2);
        u.movement_start = u.movement;
    });
    if visible {
        spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(54), None);
    }
    let kind = if visible || !known_only {
        ids.warrior
    } else {
        ids.builder
    };
    spawn_unit(r, &mut w, PlayerId::new(1), kind, destination, None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |p, _, _| {
        p.discovered.insert(destination.index());
    });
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
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(1);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let scout = spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(49), None);
    spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(52), None);
    w.edit_unit(scout, |u| {
        u.movement = Mp::from_whole(3);
        u.movement_start = u.movement;
    });
    crate::visibility::survey_world(r, &mut w, actor);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let path = q
        .exploration_route(scout, PlotId::new(53), false, false)
        .unwrap();
    assert_eq!((path[1].turn, path[1].remaining), (0, Mp::ZERO));
    assert_eq!((path[2].turn, path[2].remaining), (1, Mp::from_whole(2)));
    assert!(!path[2].can_stop);
    assert_eq!(path[3].turn, 1);
}

// A visible barbarian controls the only exit even when the order is
// allowed to plan through unknown tiles (XP2 flags 0x100a).
#[test]
fn projected_builder_checks_capture_risk_without_known_only() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let start = PlotId::new(51);
    let destination = PlotId::new(53);
    for i in 0..108 {
        if !(48..60).contains(&i) && i != 64 {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    spawn_unit(r, &mut w, actor, ids.settler, PlotId::new(48), None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(2),
        ids.settler,
        PlotId::new(59),
        None,
    );
    let unit = spawn_unit(r, &mut w, actor, ids.builder, start, None);
    w.edit_unit(unit, |u| {
        u.movement = Mp::from_whole(2);
        u.movement_start = u.movement;
    });
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(1),
        ids.warrior,
        PlotId::new(64),
        None,
    );
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    for avoid_land_danger in [true, false] {
        let mut sim = Simulator::from_snapshot(state.clone());
        sim.execute(
            actor,
            Command::Movement(MovementOrder::ProjectedMove {
                unit,
                destination,
                known_only: false,
                avoid_land_danger,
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
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    for i in 49..=54 {
        w.set_terrain(PlotId::new(i), Terrain::Coast, false);
    }
    spawn_unit(r, &mut w, actor, ids.settler, PlotId::new(48), None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(2),
        ids.settler,
        PlotId::new(59),
        None,
    );
    spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(55), None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(1),
        ids.archer,
        PlotId::new(66),
        None,
    );
    let unit = spawn_unit(r, &mut w, actor, ids.galley, PlotId::new(49), None);
    w.edit_unit(unit, |u| {
        u.movement = Mp::from_whole(3);
        u.movement_start = u.movement;
    });
    let destination = PlotId::new(54);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::survey_world(r, &mut w, actor);
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let influence = q.observed_influence();
    assert!(influence[53] > 0);
    assert!(
        q.known_move_to(unit, destination, Some((&influence, true)))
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
        }),
    )
    .unwrap();
    let ship = sim.state().units().get(unit).unwrap();
    assert_eq!(ship.plot, PlotId::new(52));
    assert!(ship.movement.is_zero());
    assert!(ship.has_pending_operation());
}

// Standard 45, 236361. An issued move charges embarkation at a
// land-to-water frontier even though the preview assumes flat land.
#[test]
fn issued_builder_move_pays_to_embark_on_the_first_unknown_coast() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let coast = PlotId::new(52);
    w.set_terrain(coast, Terrain::Coast, false);
    w.player_mut(actor)
        .unwrap()
        .insert_tech(r.embark_tech.unwrap());
    let unit = spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(51), None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |s, _, _| {
        s.visible.remove(coast.index());
        s.discovered.remove(coast.index());
    });
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let preview = q.ordered_route(unit, coast).unwrap()[0];
    assert_eq!((preview.embarked, preview.remaining), (false, Mp::ONE));
    let u = w.state().units().get(unit).unwrap();
    let issued = search::move_to(r, w.state(), &mut rt, u, coast).unwrap()[0];
    assert_eq!((issued.embarked, issued.remaining), (true, Mp::ZERO));
}

// Standard seed 46, 109868. An unrevealed coast is a valid search
// node, but a known shore beyond it must admit a landing.
#[test]
fn returning_from_unexplored_coast_checks_embarkation_and_cliffs() {
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let start = PlotId::new(51);
    let coast = PlotId::new(52);
    let goal = PlotId::new(53);
    for (embark, cliff) in [(false, false), (true, false), (true, true)] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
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
            w.player_mut(actor)
                .unwrap()
                .insert_tech(r.embark_tech.unwrap());
        }
        if cliff {
            w.set_cliff(coast, Direction::East);
        }
        let unit = spawn_unit(r, &mut w, actor, ids.warrior, start, None);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        w.update_player_sight(actor, |s, _, _| {
            s.visible.remove(coast.index());
            s.discovered.remove(coast.index());
        });
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert_eq!(q.ordered_route(unit, goal).unwrap()[0].plot, coast);
        assert_eq!(q.projected_leg(unit, coast).unwrap()[0].plot, coast);
        assert_eq!(q.projected_leg(unit, goal).is_some(), embark && !cliff);
        assert_eq!(q.attack_leg(unit, goal).is_some(), embark && !cliff);
    }
}

// Standard seed 46, 94097. The scout remembered woods at (42,10)
// after a builder cleared the tile outside barbarian sight.
#[test]
fn issued_exploration_prices_cleared_woods_without_updating_memory() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(1);
    let goal = PlotId::new(52);
    w.set_feature(goal, Feature::Woods);
    let scout = spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(51), None);
    w.edit_unit(scout, |u| {
        u.movement = Mp::from_whole(3);
        u.movement_start = u.movement;
    });
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |s, _, _| {
        s.visible.remove(goal.index());
    });
    w.set_feature(goal, Feature::None);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let preview = |q: &mut SpatialQueries<'_>| {
        q.exploration_route(scout, goal, false, false).unwrap()[0].remaining
    };
    assert_eq!(preview(&mut q), Mp::ONE);
    let issued = q.exploration_leg(scout, goal, false).unwrap();
    assert_eq!(issued[0].remaining, Mp::from_whole(2));
    assert_eq!(preview(&mut q), Mp::ONE);
}

// Standard seed 45, action 49091. Entering unseen woods from a known
// tile costs two moves, but from another unseen tile costs just one.
#[test]
fn issued_exploration_prices_roughness_only_on_the_first_unknown_step() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(1);
    let middle = PlotId::new(52);
    let goal = PlotId::new(53);
    w.set_feature(middle, Feature::Woods);
    w.set_terrain(goal, Terrain::Grassland, true);
    let scout = spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(51), None);
    w.edit_unit(scout, |u| {
        u.movement = Mp::from_whole(3);
        u.movement_start = u.movement;
    });
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |s, _, _| {
        for p in [middle, goal] {
            s.discovered.remove(p.index());
            s.visible.remove(p.index());
        }
    });
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let planned = q.exploration_route(scout, goal, false, false).unwrap();
    assert_eq!(planned[0].remaining, Mp::from_whole(2));
    let issued = q.exploration_leg(scout, goal, false).unwrap();
    assert_eq!(issued.len(), 2);
    assert_eq!((issued[0].plot, issued[0].remaining), (middle, Mp::ONE));
    assert_eq!((issued[1].turn, issued[1].remaining), (0, Mp::ZERO));
    // With no exploration flag the same first edge is still priced.
    assert_eq!(
        q.ordered_route(scout, middle).unwrap()[0].remaining,
        Mp::from_whole(2)
    );
    let unit = w.state().units().get(scout).unwrap();
    let issued = search::move_to(r, w.state(), &mut rt, unit, middle).unwrap();
    assert_eq!(issued[0].remaining, Mp::ONE);
}

// Standard seed 45, 58378. The scout entered an undiscovered city
// across a river for one move. Further on, a river on the edge back
// into explored land still counted against the scout's balance.
#[test]
fn ordinary_order_prices_city_entry_and_known_river_on_return() {
    let (r, ids) = stock_rules();
    for city in [true, false] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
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
            let settler = spawn_unit(r, &mut w, owner, ids.settler, middle, None);
            crate::lifecycle::apply_found_city(
                r,
                ids,
                &mut w,
                owner,
                settler,
                middle,
                String::new(),
            );
        } else {
            w.set_river(middle, Direction::East);
        }
        let scout = spawn_unit(r, &mut w, actor, ids.scout, start, None);
        w.edit_unit(scout, |u| {
            u.movement = Mp::from_whole(3);
            u.movement_start = u.movement;
        });
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::survey_world(r, &mut w, actor);
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        w.update_player_sight(actor, |s, _, _| {
            s.discovered.remove(middle.index());
            s.visible.remove(middle.index());
        });
        let unit = w.state().units().get(scout).unwrap();
        let target = if city { middle } else { goal };
        let path = search::move_to(r, w.state(), &mut rt, unit, target).unwrap();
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
fn issued_barbarian_exploration_prices_hidden_city_control_only_on_execution() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    let city = PlotId::new(64);
    let goal = PlotId::new(52);
    let settler = spawn_unit(r, &mut w, owner, ids.settler, city, None);
    crate::lifecycle::apply_found_city(r, ids, &mut w, owner, settler, city, String::new());
    let scout = spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(51), None);
    w.edit_unit(scout, |u| {
        u.movement = Mp::from_whole(3);
        u.movement_start = u.movement;
    });
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |s, _, _| {
        s.discovered.remove(city.index());
        s.visible.remove(city.index());
    });
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let preview = |q: &mut SpatialQueries<'_>| {
        q.exploration_route(scout, goal, false, false).unwrap()[0].remaining
    };
    assert_eq!(preview(&mut q), Mp::from_whole(2));
    let path = q.exploration_leg(scout, goal, false).unwrap();
    assert_eq!((path[0].plot, path[0].remaining), (goal, Mp::ZERO));
    assert_eq!(preview(&mut q), Mp::from_whole(2));
}

// Standard 45, 200853. The scout crossed this ground before the
// encampment was built. Only the issued route pays its control in fog.
#[test]
fn issued_barbarian_exploration_checks_an_encampment_completed_in_fog() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    let [center, post, goal, start] = [66, 64, 52, 51].map(PlotId::new);
    let settler = spawn_unit(r, &mut w, owner, ids.settler, center, None);
    let city =
        crate::lifecycle::apply_found_city(r, ids, &mut w, owner, settler, center, String::new());
    let scout = spawn_unit(r, &mut w, actor, ids.scout, start, None);
    let escort_start = PlotId::new(63);
    let guard = spawn_unit(r, &mut w, actor, ids.archer, escort_start, None);
    let captive = spawn_unit(r, &mut w, actor, ids.settler, escort_start, None);
    w.link_escort(guard, captive);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |s, _, _| {
        s.visible.remove(post.index());
    });
    w.claim_plot_for_city(city, post);
    crate::economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        c6_state::ProductionItem::District {
            kind: ids.encampment,
            plot: post,
        },
    );
    let district = w.state().board().district(post).unwrap();
    for pillaged in [false, true] {
        w.edit_district(district, |d| d.pillaged = pillaged);
        let rt = SimRuntime::rebuild(w.state());
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        let path = q.exploration_leg(scout, goal, false).unwrap();
        assert_eq!(path[0].remaining.is_zero(), !pillaged);
        // Standard 43, 215626. The known route pays the same control
        // and a ranged escort cannot enter the intact enemy encampment.
        let known = q.known_move_to(scout, goal, None).unwrap();
        assert_eq!(known[0].remaining.is_zero(), !pillaged);
        assert_eq!(q.known_move_to(captive, post, None).is_some(), pillaged);
        assert!(q.projected_move_to(captive, post).is_some());
        let preview = q.exploration_route(scout, goal, false, false).unwrap();
        assert_eq!(preview[0].remaining, Mp::from_whole(2));
    }
}

// Standard 46 event 55727 charges control entering the first unknown
// plot. Standard 43 event 29589 skips it between two unknown plots.
#[test]
fn scout_prices_control_when_either_end_of_the_step_is_discovered() {
    let (r, ids) = stock_rules();
    for (known_middle, known_goal) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let actor = PlayerId::new(0);
        let middle = PlotId::new(52);
        let goal = PlotId::new(53);
        let enemy = PlotId::new(64);
        for i in 0..108 {
            if !(48..60).contains(&i) && i != enemy.index() as u32 {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        let scout = spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(51), None);
        w.edit_unit(scout, |u| {
            u.movement = Mp::from_whole(3);
            u.movement_start = u.movement;
        });
        spawn_unit(r, &mut w, PlayerId::new(1), ids.spearman, enemy, None);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::survey_world(r, &mut w, actor);
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        w.update_player_sight(actor, |s, _, _| {
            assert!(s.visible.contains(enemy.index()));
            for (p, discovered) in [(middle, known_middle), (goal, known_goal)] {
                s.visible.remove(p.index());
                if !discovered {
                    s.discovered.remove(p.index());
                }
            }
        });
        let unit = w.state().units().get(scout).unwrap();
        let path = search::move_to(r, w.state(), &mut rt, unit, goal).unwrap();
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
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let goal = PlotId::new(51);
    for start in [49, 50] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_terrain(goal, Terrain::Plains, false);
        w.set_feature(goal, Feature::Rainforest);
        spawn_unit(r, &mut w, actor, ids.settler, goal, None);
        let unit = spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(start), None);
        w.edit_unit(unit, |u| {
            u.movement = Mp::from_whole(2);
            u.movement_start = u.movement;
        });
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        let risk = q.civilian_danger();
        let path = q.projected_safe_move_to(unit, goal, &risk);
        if start == 50 {
            assert!(path.is_none());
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
    let (r, ids) = stock_rules();
    for start in [49, 50] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let actor = PlayerId::new(0);
        for i in 0..108 {
            if !(48..60).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        let stack = PlotId::new(51);
        let defender = PlotId::new(52);
        w.set_terrain(stack, Terrain::Grassland, true);
        spawn_unit(r, &mut w, actor, ids.warrior, stack, None);
        spawn_unit(r, &mut w, PlayerId::new(1), ids.warrior, defender, None);
        let unit = spawn_unit(r, &mut w, actor, ids.warrior, PlotId::new(start), None);
        w.edit_unit(unit, |u| {
            u.movement = Mp::from_whole(2);
            u.movement_start = u.movement;
        });
        crate::visibility::survey_world(r, &mut w, actor);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        assert!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(defender.index())
        );
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        let path = q.projected_route(unit, PlotId::new(53), None, &[]);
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
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let city = PlotId::new(52);
    let field = PlotId::new(53);
    let settler = spawn_unit(r, &mut w, actor, ids.settler, city, None);
    crate::lifecycle::apply_found_city(r, ids, &mut w, actor, settler, city, String::new());
    for plot in [city, field] {
        spawn_unit(r, &mut w, actor, ids.builder, plot, None);
    }
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(1),
        ids.warrior,
        PlotId::new(64),
        None,
    );
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert!(q.next_turn_danger()[city.index()] > 0);
    let risk = q.capture_risk();
    assert_eq!(risk[city.index()], 0);
    assert!(risk[field.index()] > 0);
}

// Standard seed 45, 93369. A builder can move to a tile held by a
// warrior when the AI assessed danger, despite a nearby hostile scout.
#[test]
fn military_defender_protects_a_destination_from_capture_but_not_attack() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let guarded = PlotId::new(52);
    let exposed = PlotId::new(53);
    let guard = spawn_unit(r, &mut w, actor, ids.warrior, guarded, None);
    spawn_unit(r, &mut w, actor, ids.builder, exposed, None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(1),
        ids.scout,
        PlotId::new(64),
        None,
    );
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert!(q.next_turn_danger()[guarded.index()] > 0);
    let risk = q.capture_risk();
    assert_eq!(risk[guarded.index()], 0);
    assert!(risk[exposed.index()] > 0);

    // Standard seed 42, 81086. A nearly defeated guard cannot
    // protect the settler when the forecast attack would kill it.
    w.edit_unit(guard, |u| u.hp = 3);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert!(q.capture_risk()[guarded.index()] > 0);

    // Standard 46, 193554. A healthy third-party warrior can be
    // attacked by the scout, but cannot cover our builder.
    w.edit_unit(guard, |u| u.hp = c6_state::Unit::MAX_HP);
    w.transfer_unit(guard, PlayerId::new(2));
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert!(q.capture_risk()[guarded.index()] > 0);
}

// Standard 44, 284097. The archer moves before the builder's pending
// order runs. A horseman can now reach one tile beyond that post.
#[cfg(feature = "native-replay")]
#[test]
fn closing_capture_risk_extends_beyond_a_vacated_guard() {
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let post = PlotId::new(52);
    let behind = PlotId::new(53);
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for i in 0..108 {
        if !(48..=53).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let start = PlotId::new(48);
    spawn_unit(r, &mut w, actor, ids.builder, start, None);
    let guard = spawn_unit(r, &mut w, actor, ids.archer, post, None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(1),
        ids.horseman,
        PlotId::new(49),
        None,
    );
    crate::visibility::survey_world(r, &mut w, actor);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let mut risk = q.civilian_danger();
    assert_eq!(risk.levels[behind.index()], 0);
    assert!(risk.for_goal(behind)[post.index()] > 0);
    w.move_unit(guard, start);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    risk.extend_capture(&mut q);
    assert!(risk.levels[behind.index()] > 0);
    assert_eq!(risk.for_goal(post)[post.index()], 0);
    assert!(risk.for_goal(behind)[post.index()] > 0);
}

// Standard 46, 163510–163584. The warrior leaves its post and an
// archer kills the adjacent threat before the builder chooses a route.
#[test]
fn a_vacated_post_protects_only_the_requested_destination() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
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
    let builder = spawn_unit(r, &mut w, actor, ids.builder, start, None);
    let guard = spawn_unit(r, &mut w, actor, ids.warrior, post, None);
    let enemy = spawn_unit(r, &mut w, PlayerId::new(1), ids.warrior, attacker, None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let initial = q.civilian_danger();
    assert!(q.projected_safe_move_to(builder, post, &initial).is_some());
    w.move_unit(guard, start);
    w.remove_unit(enemy);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert!(q.projected_safe_move_to(builder, post, &initial).is_some());
    assert!(
        q.projected_safe_move_to(builder, attacker, &initial)
            .is_none()
    );
    #[cfg(feature = "native-replay")]
    {
        let mut closing = initial.clone();
        closing.extend_capture(&mut q);
        assert_eq!(closing.for_goal(attacker), initial.for_goal(attacker));
    }
    let refreshed = q.civilian_danger();
    assert!(
        q.projected_safe_move_to(builder, attacker, &refreshed)
            .is_some()
    );
}

// Standard 43, event 65738. The issued attack order can approach a
// distant defender, but a ranged unit cannot claim a melee attack.
#[test]
fn ranged_attack_move_approaches_without_entering_the_defenders_plot() {
    let (r, ids) = stock_rules();
    for origin in [50, 51] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let actor = PlayerId::new(0);
        for (owner, plot) in [(actor, 48), (PlayerId::new(2), 11)] {
            spawn_unit(r, &mut w, owner, ids.settler, PlotId::new(plot), None);
        }
        let [start, stop, destination] = [origin, 51, 52].map(PlotId::new);
        w.set_feature(stop, Feature::Marsh);
        let unit = spawn_unit(r, &mut w, actor, ids.slinger, start, None);
        let defender = spawn_unit(r, &mut w, PlayerId::new(1), ids.spearman, destination, None);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        assert!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(destination.index())
        );
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert!(q.attack_route(unit, destination).is_none());
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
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
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let destination = PlotId::new(53);
    spawn_unit(r, &mut w, actor, ids.settler, PlotId::new(48), None);
    spawn_unit(
        r,
        &mut w,
        PlayerId::new(2),
        ids.settler,
        PlotId::new(11),
        None,
    );
    let unit = spawn_unit(r, &mut w, actor, ids.slinger, PlotId::new(51), None);
    w.edit_unit(unit, |u| {
        u.movement = Mp::from_whole(2);
        u.movement_start = u.movement;
        u.attacks_remaining = 1;
    });
    let enemy = spawn_unit(r, &mut w, PlayerId::new(1), ids.warrior, destination, None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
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
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let goal = PlotId::new(53);
    for (guard, feature) in [
        (64, Feature::None),
        (64, Feature::Woods),
        (63, Feature::None),
        (63, Feature::Woods),
    ] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for i in 0..108 {
            if !(49..=53).contains(&i) && i != guard {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_feature(goal, feature);
        spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(49), None);
        spawn_unit(r, &mut w, actor, ids.warrior, PlotId::new(guard), None);
        spawn_unit(
            r,
            &mut w,
            PlayerId::new(1),
            ids.scout,
            PlotId::new(50),
            None,
        );
        crate::visibility::survey_world(r, &mut w, actor);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert_eq!(q.capture_risk()[goal.index()] > 0, feature == Feature::None);
    }
}

// Standard 44, 253163. The scout can attack a guard on either
// tile, but only has one movement point left to enter an empty tile.
#[test]
fn guarded_intermediate_step_checks_the_attackers_remaining_movement() {
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    for feature in [Feature::None, Feature::Woods] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for i in 0..108 {
            if !(49..=54).contains(&i) && i != 64 {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        let post = PlotId::new(53);
        w.set_feature(post, feature);
        let builder = spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(64), None);
        spawn_unit(r, &mut w, actor, ids.warrior, post, None);
        spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(49), None);
        spawn_unit(
            r,
            &mut w,
            PlayerId::new(1),
            ids.scout,
            PlotId::new(50),
            None,
        );
        crate::visibility::survey_world(r, &mut w, actor);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        let risk = q.civilian_danger();
        assert!(q.projected_safe_move_to(builder, post, &risk).is_some());
        let route = q.projected_safe_move_to(builder, PlotId::new(54), &risk);
        assert_eq!(route.is_some(), feature == Feature::Woods);
    }
}

// Standard 43, 184665 and 209780. Both a lone archer and an archer
// escorting a settler can fire after entering a controlled flat tile.
#[test]
fn ranged_influence_in_control_checks_movement_before_the_lock() {
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let goal = PlotId::new(53);
    for (feature, escort, influence) in [
        (Feature::None, false, 25),
        (Feature::None, true, 25),
        (Feature::Woods, false, 0),
        (Feature::Woods, true, 0),
    ] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for i in 0..108 {
            if !(49..=53).contains(&i) && i != 63 {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_feature(PlotId::new(51), feature);
        spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(49), None);
        spawn_unit(r, &mut w, actor, ids.warrior, PlotId::new(63), None);
        let enemy = PlayerId::new(1);
        let origin = PlotId::new(50);
        let archer = spawn_unit(r, &mut w, enemy, ids.archer, origin, None);
        if escort {
            let settler = spawn_unit(r, &mut w, enemy, ids.settler, origin, None);
            w.link_escort(archer, settler);
        }
        crate::visibility::survey_world(r, &mut w, actor);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert_eq!(q.observed_influence()[goal.index()], influence);
        assert_eq!(q.civilian_danger().levels[goal.index()] > 0, influence > 0);
    }
}

// Standard seed 43, 68240. A warrior shares its origin with a newly
// trained slinger. It must find a legal attack position before striking.
#[test]
fn attack_move_leaves_a_crowded_origin_before_melee() {
    let (r, ids) = stock_rules();
    for stacked in [false, true] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let actor = PlayerId::new(0);
        for (owner, plot) in [(actor, 48), (PlayerId::new(2), 11)] {
            spawn_unit(r, &mut w, owner, ids.settler, PlotId::new(plot), None);
        }
        let [start, destination, flank] = [51, 52, 63].map(PlotId::new);
        w.set_terrain(PlotId::new(39), Terrain::Mountain, false);
        let unit = spawn_unit(r, &mut w, actor, ids.warrior, start, None);
        if stacked {
            spawn_unit(r, &mut w, actor, ids.slinger, start, None);
        }
        let enemy = spawn_unit(r, &mut w, PlayerId::new(1), ids.horseman, destination, None);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        let route = q.attack_route(unit, destination).unwrap();
        assert_eq!(route[0].plot, if stacked { flank } else { destination });
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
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
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(1);
    let [center, start, post, woods, archer] = [50, 51, 52, 53, 54].map(PlotId::new);
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let settler = spawn_unit(r, &mut w, actor, ids.settler, center, None);
    let city =
        crate::lifecycle::apply_found_city(r, ids, &mut w, actor, settler, center, String::new());
    w.claim_plot_for_city(city, post);
    w.set_terrain(post, Terrain::Grassland, true);
    w.set_feature(woods, Feature::Woods);
    let rt = SimRuntime::rebuild(w.state());
    crate::economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        c6_state::ProductionItem::District {
            kind: ids.encampment,
            plot: post,
        },
    );
    let district = w.state().board().district(post).unwrap();
    let prophet = spawn_unit(r, &mut w, actor, ids.great_prophet, start, None);
    spawn_unit(r, &mut w, enemy, ids.archer, archer, None);
    spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(55), None);
    for pillaged in [false, true] {
        w.edit_district(district, |d| d.pillaged = pillaged);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        let danger = q.civilian_danger();
        assert_eq!(danger.levels[post.index()] > 0, pillaged);
        assert_eq!(
            q.projected_safe_move_to(prophet, post, &danger)
                .is_some_and(|path| path.last().is_some_and(|step| step.turn == 0)),
            !pillaged
        );
    }
}

// Standard seed 44, 142440. The archer threatens the hill across
// rough terrain despite having no route onto it this turn.
#[test]
fn projected_builder_avoids_an_unguarded_hill_in_archer_range() {
    let (r, ids) = stock_rules();
    for guarded in [false, true] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let actor = PlayerId::new(0);
        let hill = PlotId::new(52);
        for i in 0..108 {
            if !(51..=55).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_terrain(hill, Terrain::Grassland, true);
        w.set_feature(PlotId::new(53), Feature::Woods);
        let builder = spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(51), None);
        w.edit_unit(builder, |u| {
            u.movement = Mp::from_whole(2);
            u.movement_start = u.movement;
        });
        if guarded {
            spawn_unit(r, &mut w, actor, ids.warrior, hill, None);
        }
        spawn_unit(
            r,
            &mut w,
            PlayerId::new(1),
            ids.archer,
            PlotId::new(54),
            None,
        );
        spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(55), None);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert_eq!(q.capture_risk()[hill.index()], 0);
        let risk = q.civilian_danger();
        assert_eq!(
            q.projected_safe_move_to(builder, hill, &risk).is_some(),
            guarded
        );
        // Standard 46, 174598. Even a guarded hill exposed to archer
        // fire is unsafe as an overnight stop on a longer route.
        assert!(
            q.projected_safe_move_to(builder, PlotId::new(53), &risk)
                .is_none()
        );
    }
}

// Vary only health and orders. Standard 45 distinguishes 16 HP
// (103916) and 31 HP (126293), while Standard 46 (56439) still
// treats a moving warrior at 42 HP as a threat.
#[test]
fn civilian_capture_risk_distinguishes_a_withdrawal_from_an_attack() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let stop = PlotId::new(52);
    spawn_unit(r, &mut w, actor, ids.settler, PlotId::new(51), None);
    let enemy = spawn_unit(
        r,
        &mut w,
        PlayerId::new(1),
        ids.warrior,
        PlotId::new(53),
        None,
    );
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let order = |allow_attack| c6_state::StandingOrder::MoveTo {
        destination: PlotId::new(56),
        allow_attack,
    };
    for (hp, activity, threatens) in [
        (16, c6_state::StandingOrder::None, true),
        (16, order(false), false),
        (16, order(true), true),
        (31, order(false), true),
        (42, order(false), true),
    ] {
        w.edit_unit(enemy, |u| {
            u.hp = hp;
            u.standing_order = activity;
        });
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert!(q.observed_influence()[stop.index()] > 0);
        assert_eq!(q.capture_risk()[stop.index()] > 0, threatens);
    }
}

// Standard 46, 102046. The scout is moving away, but the builder
// still avoids the adjacent hill on its first step.
#[test]
fn wounded_explorer_on_the_move_still_threatens_a_builder() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let hill = PlotId::new(52);
    w.set_terrain(hill, Terrain::Grassland, true);
    let builder = spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(51), None);
    let scout = spawn_unit(
        r,
        &mut w,
        PlayerId::new(1),
        ids.scout,
        PlotId::new(53),
        None,
    );
    w.edit_unit(scout, |u| {
        u.hp = 13;
        u.standing_order = c6_state::StandingOrder::MoveTo {
            destination: PlotId::new(56),
            allow_attack: false,
        };
    });
    spawn_unit(r, &mut w, actor, ids.scout, PlotId::new(54), None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let risk = q.capture_risk();
    assert!(risk[hill.index()] > 0);
    let risk = q.civilian_danger();
    let detour = q.projected_safe_move_to(builder, hill, &risk).unwrap();
    assert_ne!(detour[0].plot, hill);
    assert_eq!(detour.last().unwrap().plot, hill);
}

// Standard 44, 207878. A city founded in fog bridges the river for
// issued movement, but the scout's preview still sees open ground.
#[test]
fn issued_move_prices_new_city_crossings_without_revealing_them() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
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
    let scout = spawn_unit(r, &mut w, actor, ids.scout, start, None);
    w.edit_unit(scout, |u| {
        u.movement = Mp::from_whole(3);
        u.movement_start = u.movement;
    });
    crate::visibility::survey_world(r, &mut w, actor);
    let owner = PlayerId::new(2);
    let settler = spawn_unit(r, &mut w, owner, ids.settler, city, None);
    crate::lifecycle::apply_found_city(r, ids, &mut w, owner, settler, city, String::new());
    let mut rt = SimRuntime::rebuild(w.state());
    let unit = w.state().units().get(scout).unwrap();
    let path = search::move_to(r, w.state(), &mut rt, unit, goal).unwrap();
    assert_eq!((path[0].plot, path[0].remaining), (city, Mp::from_whole(2)));
    assert_eq!((path[1].plot, path[1].remaining), (goal, Mp::from_whole(1)));
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert_eq!(
        q.ordered_route(scout, goal).unwrap().last().unwrap().turn,
        1
    );
}

// Standard 42, 144661. A trader has connected two previously surveyed
// plots. The warrior's issued route gets the road discount in fog.
#[test]
fn issued_attack_prices_new_roads_without_revealing_them_in_previews() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let middle = PlotId::new(52);
    let goal = PlotId::new(53);
    w.set_feature(goal, Feature::Marsh);
    let warrior = spawn_unit(r, &mut w, actor, ids.warrior, PlotId::new(51), None);
    w.edit_unit(warrior, |u| {
        u.movement = Mp::from_whole(2);
        u.movement_start = u.movement;
    });
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    w.update_player_sight(actor, |s, _, _| {
        for p in [middle, goal] {
            assert!(s.discovered.contains(p.index()));
            s.visible.remove(p.index());
        }
    });
    for p in [middle, goal] {
        w.set_route(p, c6_core::RouteTier::Ancient);
    }
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    assert_eq!(
        q.ordered_route(warrior, goal).unwrap().last().unwrap().turn,
        1
    );
    let issued = q.attack_leg(warrior, goal).unwrap();
    assert_eq!(
        (issued[0].plot, issued[1].plot, issued[1].turn),
        (middle, goal, 0)
    );
    assert_eq!(
        q.ordered_route(warrior, goal).unwrap().last().unwrap().turn,
        1
    );
}

// Standard seed 45, 179187. Ordered movement does not reapply the
// chariot's clear-terrain bonus at projected turn boundaries.
#[test]
fn chariot_orders_preserve_the_start_bonus_only_on_the_current_leg() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    for i in 0..108 {
        if !(48..60).contains(&i) {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
    let chariot = spawn_unit(r, &mut w, actor, ids.heavy_chariot, PlotId::new(49), None);
    let refreshed = individual_movement(r, w.state(), w.state().units().get(chariot).unwrap());
    assert_eq!(refreshed, Mp::from_whole(3));
    w.edit_unit(chariot, |u| {
        u.movement = refreshed;
        u.movement_start = refreshed;
    });
    crate::visibility::survey_world(r, &mut w, actor);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
    let path = q
        .known_move_to(chariot, PlotId::new(55), Some((&[0; 108], true)))
        .unwrap();
    assert_eq!(
        path.iter()
            .map(|a| (a.turn, a.remaining.q8()))
            .collect::<Vec<_>>(),
        [(0, 512), (0, 256), (0, 0), (1, 256), (1, 0), (2, 256)]
    );
}

// Standard 43, 117172. The horse archer has one MP left after
// crossing the marsh. The scout blocks actual movement but not the
// influence projected onto the rainforest behind it.
#[test]
fn ranged_influence_uses_occupied_positions_with_movement_left() {
    let (r, ids) = stock_rules();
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
        (ids.slinger, false, 0),
    ] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for i in 0..108 {
            if !(51..=55).contains(&i) {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        w.set_feature(goal, Feature::Rainforest);
        w.set_feature(marsh, Feature::Marsh);
        let builder = spawn_unit(r, &mut w, actor, ids.builder, start, None);
        w.edit_unit(builder, |u| {
            u.movement = Mp::from_whole(2);
            u.movement_start = u.movement;
        });
        spawn_unit(r, &mut w, actor, ids.scout, marsh, None);
        let archer = spawn_unit(r, &mut w, PlayerId::new(1), kind, enemy, None);
        if escort {
            let civilian = spawn_unit(r, &mut w, PlayerId::new(1), ids.builder, enemy, None);
            w.link_escort(archer, civilian);
        }
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert_eq!(q.next_turn_danger()[goal.index()], 0);
        assert_eq!(q.observed_influence()[goal.index()], influence);
        assert_eq!(q.capture_risk()[goal.index()], 0);
        let risk = q.civilian_danger();
        assert_eq!(
            q.projected_safe_move_to(builder, goal, &risk).is_some(),
            influence == 0
        );
        // Standard 43, 124589. A 0x9009 settler also rejects the
        // exposed step. Water-only avoidance still allows this land route.
        assert_eq!(
            q.known_move_to(builder, goal, Some((&risk.levels, false)))
                .is_some(),
            influence == 0
        );
        assert!(
            q.known_move_to(builder, goal, Some((&risk.levels, true)))
                .is_some()
        );
    }
}

// Standard 43, 195004. The builder reaches the plains with its last move.
// Standard 42, 358929 spends a full turn leaving unclaimed water for grass.
#[test]
fn claimed_water_waives_the_landing_surcharge_only_on_departure() {
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let [home, start, coast, land] = [49, 51, 52, 53].map(PlotId::new);
    for claimed in [false, true] {
        let mut state = tactical_board();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        // Isolate the sea lane so an early landing cannot detour around it.
        for p in w.state().board().geometry().neighbors_raw(start) {
            if p != coast {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        w.set_terrain(start, Terrain::Coast, false);
        w.set_terrain(coast, Terrain::Coast, false);
        let settler = spawn_unit(r, &mut w, actor, ids.settler, home, None);
        let city =
            crate::lifecycle::apply_found_city(r, ids, &mut w, actor, settler, home, String::new());
        if claimed {
            w.claim_plot_for_city(city, coast);
        }
        w.player_mut(actor).unwrap().insert_tech(ids.sailing);
        let unit = spawn_unit(r, &mut w, actor, ids.builder, start, None);
        w.edit_unit(unit, |u| u.embarked = true);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, &mut w, &mut rt);
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(
            actor,
            Command::Movement(MovementOrder::ProjectedMove {
                unit,
                destination: land,
                known_only: false,
                avoid_land_danger: true,
            }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        if claimed {
            assert_eq!((u.plot, u.movement, u.embarked), (land, Mp::ZERO, false));
            let reverse = evaluate_step(
                r,
                sim.state(),
                sim.runtime(),
                unit,
                land,
                coast,
                false,
                false,
            )
            .unwrap();
            assert_eq!(reverse.cost, Mp::from_whole(3));
        } else {
            assert_eq!((u.plot, u.movement, u.embarked), (coast, Mp::ONE, true));
        }
    }
}

// Standard 43, 207707 and 207717. An archer escorts the captured
// settler beside a hostile city. No defender can enter the wooded hill.
#[test]
fn civilian_route_avoids_the_exposed_side_of_a_visible_unwalled_city() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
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
    let founder = spawn_unit(r, &mut w, owner, ids.settler, city, None);
    crate::lifecycle::apply_found_city(r, ids, &mut w, owner, founder, city, String::new());
    let settler = spawn_unit(r, &mut w, actor, ids.settler, start, None);
    let archer = spawn_unit(r, &mut w, actor, ids.archer, start, None);
    w.link_escort(archer, settler);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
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
            w.update_player_sight(actor, |s, _, _| {
                s.visible.remove(city.index());
            });
        }
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        assert_eq!(q.capture_risk()[hill.index()], 0);
        let risk = q.civilian_danger();
        let exposure = risk.for_goal(hill);
        assert_eq!(exposure[hill.index()] > 0, visible);
        for unit in [settler, archer] {
            assert_eq!(
                q.known_move_to(unit, hill, Some((&exposure, false)))
                    .is_none(),
                visible
            );
            assert!(
                q.known_move_to(unit, hill, Some((&exposure, true)))
                    .is_some()
            );
        }
    }
}

// Standard 45, 285351. An escort and a horseman still waiting for
// Enter Formation both guard slower civilian captives.
#[test]
fn a_captors_personal_moves_do_not_extend_the_captives_reach() {
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let enemy = PlayerId::new(1);
    let [start, near, far] = [50, 52, 53].map(PlotId::new);
    spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(49), None);
    spawn_unit(r, &mut w, actor, ids.builder, PlotId::new(54), None);
    let guard = spawn_unit(r, &mut w, enemy, ids.horseman, start, None);
    let captive = spawn_unit(r, &mut w, enemy, ids.builder, start, None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let check = |s: &GameState, reaches_far| {
        let rt = SimRuntime::rebuild(s);
        let mut q = SpatialQueries::new(r, s, &rt, actor);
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
    let (r, ids) = stock_rules();
    let mut state = tactical_board();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(1);
    let owner = PlayerId::new(0);
    let [start, goal, plot, center] = [50, 51, 52, 53].map(PlotId::new);
    let founder = spawn_unit(r, &mut w, owner, ids.settler, center, None);
    let city =
        crate::lifecycle::apply_found_city(r, ids, &mut w, owner, founder, center, String::new());
    w.place_wonder_site(c6_state::WonderSite {
        plot,
        city,
        kind: ids.oracle,
        connections: [None; 2],
    });
    let builder = spawn_unit(r, &mut w, actor, ids.builder, start, None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    for visible in [true, false] {
        if !visible {
            w.update_player_sight(actor, |s, _, _| {
                s.visible.remove(plot.index());
            });
        }
        let mut q = SpatialQueries::new(r, w.state(), &rt, actor);
        let risk = q.civilian_danger();
        assert_eq!(risk.levels[goal.index()], u16::from(visible));
        assert_eq!(risk.levels[start.index()], 0);
        assert_eq!(q.observed_influence()[goal.index()], u16::from(visible));
        let path = q.projected_safe_move_to(builder, goal, &risk).unwrap();
        assert_eq!(path.last().unwrap().turn > 0, visible);
    }
}
