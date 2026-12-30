//! End-to-end simulator tests.

use super::{Command, CommandError, GameEvent, Simulator};
use crate::world::{MapProfile, MatchConfig};
use crate::{CityOrder, CombatOrder, ProgressionOrder, UnitOrder};
use crate::{combat, visibility};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_rules::{AttackMode, stock_rules};
use c6_state::{DeltaLog, GameState, PlayerKind, ProductionItem, StandingOrder, Unit};
use std::sync::Arc;

#[test]
fn vertical_slice_found_move_research_produce_combat_and_snapshot() {
    let mut sim = Simulator::new_stock(MatchConfig {
        seed: 42,
        map_seed: 42,
        profile: MapProfile::Custom {
            width: 24,
            height: 16,
            wrap_x: true,
        },
        major_players: 2,
        city_states: 1,
        barbarians: true,
        tribal_villages: true,
        turn_limit: 50,
    })
    .with_runtime_verification(true);

    let ids = sim.stock_ids();
    let p0 = PlayerId::new(0);
    assert_eq!(sim.state().active_player(), p0);

    // Find player 0's settler and found a capital.
    let settler = sim
        .state()
        .players()
        .get(p0)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&uid| sim.state().units().get(uid).unwrap().kind == ids.settler)
        .unwrap();

    let report = sim
        .execute(
            p0,
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: "Rome".into(),
            }),
        )
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|e| matches!(e, GameEvent::CityFounded { .. }))
    );

    // EndTurn must reject until obligations (tech, production) are resolved!
    assert!(matches!(
        sim.execute(p0, Command::EndTurn),
        Err(CommandError::PendingObligation(_))
    ));

    let city = sim.state().players().get(p0).unwrap().cities[0];
    sim.execute(
        p0,
        Command::Progression(ProgressionOrder::ChooseTech { tech: ids.mining }),
    )
    .unwrap();
    assert_eq!(
        sim.state().players().get(p0).unwrap().current_civic,
        Some(ids.c_code_of_laws)
    );
    sim.execute(
        p0,
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Unit(ids.warrior),
        }),
    )
    .unwrap();

    // Snapshot round-trip through JSON must produce identical GameState!
    let snap = sim.snapshot();
    let json = serde_json::to_string(&snap).unwrap();
    let restored: GameState = serde_json::from_str(&json).unwrap();
    assert_eq!(snap, restored);

    // Now EndTurn succeeds and advances to Player 1.
    sim.execute(p0, Command::EndTurn).unwrap();
    assert_eq!(sim.state().active_player(), PlayerId::new(1));
}

#[test]
fn combat_forecast_matches_execution_strengths_and_river_penalty() {
    let (rules, ids) = stock_rules();
    let mut state = GameState::new(
        7,
        7,
        100,
        c6_state::Board::new(10, 8, false, c6_rules::Terrain::Grassland),
        rules.wonders.len(),
    );
    let mut deltas = DeltaLog::new();
    let (p0, p1, u0, u1, p_atk, p_def) = {
        let mut w = state.world_mut(&mut deltas);
        let p0 = w.add_player(c6_state::Player::new(
            PlayerId::NONE,
            "A".into(),
            PlayerKind::Major,
            80,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        ));
        let p1 = w.add_player(c6_state::Player::new(
            PlayerId::NONE,
            "B".into(),
            PlayerKind::Major,
            80,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        ));
        w.set_war(p0, p1, true);
        let p_atk = w.state().board().geometry().plot_at(4, 4).unwrap();
        let p_def = w
            .state()
            .board()
            .geometry()
            .neighbor(p_atk, c6_core::Direction::East)
            .unwrap();
        w.set_river(p_atk, c6_core::Direction::East);
        let mp = MovementPoints::from_whole(2);
        let mk = |owner, plot| Unit {
            id: UnitId::NONE,
            tribe: None,
            owner,
            kind: ids.warrior,
            plot,
            hp: 100,
            movement: mp,
            movement_start: mp,
            has_moved: false,
            moved_into_zoc: false,
            attacks_remaining: 1,
            charges: 0,
            xp: 0,
            level: 0,
            promotions: Default::default(),
            promotion_choices: None,
            formation: Default::default(),
            escort: None,
            fortified_turns: 0,
            embarked: false,
            fuel_penalty: 0,
            standing_order: StandingOrder::None,
            avoid_capture: false,
            acted_this_turn: false,
            eligible_to_heal: true,
            religion: None,
        };
        let u0 = w.spawn_unit(mk(p0, p_atk));
        let u1 = w.spawn_unit(mk(p1, p_def));
        (p0, p1, u0, u1, p_atk, p_def)
    };
    let mut sim =
        Simulator::from_parts(Arc::clone(rules), ids, state).with_runtime_verification(true);
    {
        let mut d = DeltaLog::new();
        let mut w = sim.state.world_mut(&mut d);
        visibility::refresh_all(&sim.rules, &mut w, &mut sim.runtime);
    }
    let plan = combat::prepare_unit_attack(
        sim.rules(),
        sim.state(),
        sim.runtime(),
        p0,
        u0,
        AttackMode::Melee,
        p_def,
    )
    .unwrap();
    let fc = combat::forecast_attack(sim.rules(), sim.state(), sim.runtime(), plan);
    // Defender gets +5 river crossing bonus -> 25 vs 20!
    assert_eq!(fc.attacker_strength, 20);
    assert_eq!(fc.defender_strength, 25);
    assert!(fc.attacker_damage > fc.defender_damage);
    let _ = (p1, u1, p_atk);

    let report = sim
        .execute(
            p0,
            Command::Combat(CombatOrder::Attack {
                attacker: u0,
                mode: AttackMode::Melee,
                plot: p_def,
            }),
        )
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|e| matches!(e, GameEvent::CombatResolved { .. }))
    );
}

#[test]
fn road_memory_is_local_and_terrain_changes_rebuild_sight() {
    use c6_core::{EntityId, PlotId, RouteTier};
    let mut sim = Simulator::new_stock(MatchConfig {
        seed: 42,
        map_seed: 42,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 1,
        barbarians: false,
        tribal_villages: false,
        turn_limit: 50,
    })
    .with_runtime_verification(true);
    let actor = PlayerId::new(0);
    let p = sim.state.players().get(actor).unwrap();
    let seen = PlotId::from_index(p.visible.iter_ones().next().unwrap());
    let hidden = PlotId::from_index(
        (0..sim.state.board().plot_count())
            .find(|&i| !p.visible.contains(i))
            .unwrap(),
    );
    let memory = p.remembered[hidden.index()];
    let mut district = DeltaLog::new();
    district.push(c6_state::Delta::SightOriginChanged {
        plot: hidden,
        before: None,
    });
    assert!(
        !sim.runtime
            .dirty_visibility_mask(&sim.state, &district)
            .contains(actor.index())
    );
    district.push(c6_state::Delta::SightOriginChanged {
        plot: seen,
        before: None,
    });
    assert!(
        sim.runtime
            .dirty_visibility_mask(&sim.state, &district)
            .contains(actor.index())
    );
    let before = sim.runtime.sight_paths.clone();
    let mut world = sim.state.world_mut(&mut sim.deltas);
    world.set_route(seen, RouteTier::Railroad);
    world.set_route(hidden, RouteTier::Modern);
    let (paths, update) = sim.runtime.sight_updates(&sim.state, &sim.deltas);
    assert!(paths.is_empty());
    assert!(update.contains(actor.index()));
    sim.publish_sight();
    assert_eq!(sim.runtime.sight_paths, before);
    let p = sim.state.players().get(actor).unwrap();
    assert_eq!(p.remembered[seen.index()].route, RouteTier::Railroad);
    assert_eq!(p.remembered[hidden.index()], memory);
    sim.deltas.clear();
    sim.state
        .world_mut(&mut sim.deltas)
        .set_feature(hidden, c6_rules::Feature::Woods);
    let (paths, update) = sim.runtime.sight_updates(&sim.state, &sim.deltas);
    assert!(update.is_empty());
    assert_eq!(paths.count() as usize, sim.state.players().len());
    sim.publish_sight();
    let mut cold = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    cold.state
        .world_mut(&mut cold.deltas)
        .set_route(seen, RouteTier::Ancient);
    let (paths, update) = cold.runtime.sight_updates(&cold.state, &cold.deltas);
    assert!(paths.contains(actor.index()));
    assert!(update.is_empty());
    cold.publish_sight();
    assert_eq!(
        cold.state.players().get(actor).unwrap().remembered[seen.index()].route,
        RouteTier::Ancient
    );
}

#[test]
fn intermediate_publication_consumes_only_sight_and_preserves_new_moves() {
    let mut sim = Simulator::new_stock(MatchConfig {
        seed: 42,
        map_seed: 42,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 1,
        barbarians: false,
        tribal_villages: false,
        turn_limit: 50,
    })
    .with_runtime_verification(true);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let uid = sim.state.players().get(a).unwrap().units[0];
    let at = sim.state.units().get(uid).unwrap().plot;
    let other = sim
        .state
        .board()
        .geometry()
        .neighbors_raw(at)
        .into_iter()
        .find(|p| p.is_some())
        .unwrap();
    let baseline = sim.runtime.sight_paths.clone();
    for to in [other, at] {
        sim.state.world_mut(&mut sim.deltas).move_unit(uid, to);
        sim.runtime
            .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
        assert!(
            sim.runtime
                .dirty_visibility_mask(&sim.state, &sim.deltas)
                .contains(a.index())
        );
        sim.publish_sight();
        assert!(
            sim.runtime
                .dirty_visibility_mask(&sim.state, &sim.deltas)
                .is_empty()
        );
        let n = sim.deltas.entries().len();
        sim.publish_sight();
        assert_eq!(sim.deltas.entries().len(), n);
    }
    assert_eq!(sim.runtime.sight_paths, baseline);
    assert_eq!(
        sim.deltas
            .entries()
            .iter()
            .filter(|d| matches!(d, c6_state::Delta::UnitMoved { .. }))
            .count(),
        2
    );
    sim.deltas.clear();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.change_weariness(a, b, 50);
    w.add_grievances(b, a, 10);
    assert!(
        sim.runtime
            .dirty_visibility_mask(&sim.state, &sim.deltas)
            .is_empty()
    );
    sim.state.world_mut(&mut sim.deltas).move_unit(uid, other);
    assert!(
        sim.runtime
            .dirty_visibility_mask(&sim.state, &sim.deltas)
            .contains(a.index())
    );
}

#[test]
fn roads_and_district_edits_during_shared_movement_use_incremental_sight() {
    use c6_core::{DistrictId, RouteTier};
    use c6_state::Delta;
    let mut sim = Simulator::new_stock(MatchConfig::default()).with_runtime_verification(true);
    let major = PlayerId::new(0);
    let minor = PlayerId::new(2);
    let id = sim.state.players().get(minor).unwrap().units[0];
    let plot = sim.state.units().get(id).unwrap().plot;
    let next = sim
        .state
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .find(|p| p.is_some())
        .unwrap();
    sim.state
        .world_mut(&mut sim.deltas)
        .add_envoys(major, minor, 3);
    sim.publish_sight();
    sim.deltas.clear();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.move_unit(id, next);
    w.set_route(plot, RouteTier::Railroad);
    sim.deltas.push(Delta::DistrictChanged {
        id: DistrictId::NONE,
        city: c6_core::CityId::NONE,
        owner: minor,
        plot,
    });
    sim.runtime
        .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
    let (mask, memory) = sim.runtime.sight_updates(&sim.state, &sim.deltas);
    for player in [major, minor] {
        assert!(mask.contains(player.index()) && memory.contains(player.index()));
    }
    assert!(visibility::units::plan(
        &sim.rules,
        &sim.state,
        &mut sim.runtime,
        mask,
        sim.deltas.pending_sight()
    ));
    sim.publish_sight();
    for player in [major, minor] {
        assert_eq!(
            sim.state.players().get(player).unwrap().remembered[plot.index()].route,
            RouteTier::Railroad
        );
    }
    sim.deltas.clear();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.move_unit(id, plot);
    w.set_feature(next, c6_rules::Feature::Woods);
    sim.deltas
        .push(Delta::SightOriginChanged { plot, before: None });
    assert!(!visibility::units::plan(
        &sim.rules,
        &sim.state,
        &mut sim.runtime,
        mask,
        sim.deltas.pending_sight()
    ));
}

mod duel_captives;
mod duel_cities;
mod gotm;

mod clan_observers;
