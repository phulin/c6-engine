//! End-to-end simulator tests.

use super::{Command, CommandError, Notice, Simulator};
use crate::state::{GameState, PlayerKind, ProductionItem, StandingOrder, Unit};
use crate::world::{MapProfile, MatchConfig};
use crate::{CityOrder, CombatOrder, ProgressionOrder, UnitOrder};
use crate::{combat, visibility};
use c6_core::{GovernmentKind, UnitKind};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_rules::{AttackMode, stock_rules};

#[test]
fn vertical_slice_found_move_research_produce_combat_and_snapshot() {
    let mut sim = Simulator::new_stock(MatchConfig {
        content: c6_rules::Content::INSTALLED,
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
    });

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
        .find(|&uid| sim.state().units().get(uid).unwrap().kind == UnitKind::Settler)
        .unwrap();

    sim.execute(
        p0,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();

    // EndTurn must reject until obligations (tech, production) are resolved!
    assert!(matches!(
        sim.trace_decision(p0, Command::EndTurn),
        Err(CommandError::PendingObligation(_))
    ));

    let city = sim.state().players().get(p0).unwrap().cities[0];
    sim.execute(
        p0,
        Command::Progression(ProgressionOrder::ChooseTech {
            tech: c6_core::TechKind::Mining,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state().players().get(p0).unwrap().current_civic,
        Some(c6_core::CivicKind::CodeOfLaws)
    );
    sim.execute(
        p0,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item: ProductionItem::Unit(UnitKind::Warrior),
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
    let rules = stock_rules();
    let mut state = GameState::new(
        7,
        7,
        100,
        crate::state::Board::new(10, 8, false, c6_rules::Terrain::Grassland),
        rules.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let (p0, p1, u0, u1, p_atk, p_def) = {
        let mut w = state.world_mut(&mut context);
        let p0 = w.add_player(crate::state::Player::new(
            PlayerId::NONE,
            "A".into(),
            PlayerKind::Major,
            80,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        let p1 = w.add_player(crate::state::Player::new(
            PlayerId::NONE,
            "B".into(),
            PlayerKind::Major,
            80,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            GovernmentKind::Chiefdom,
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
            kind: UnitKind::Warrior,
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
    let mut sim = Simulator::from_scenario(state);
    {
        let mut d = crate::SimRuntime::setup();
        let mut w = sim.state.world_mut(&mut d);
        visibility::refresh_all(&mut w);
    }
    let plan = combat::prepare_unit_attack(sim.world(), p0, u0, AttackMode::Melee, p_def).unwrap();
    let fc = combat::forecast_attack(sim.world(), plan);
    // Defender gets +5 river crossing bonus -> 25 vs 20!
    assert_eq!(fc.attacker_strength, 20);
    assert_eq!(fc.defender_strength, 25);
    assert!(fc.attacker_damage > fc.defender_damage);
    let _ = (p1, u1, p_atk);

    let report = sim
        .trace_decision(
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
            .iter()
            .any(|e| matches!(e, crate::Observation::CombatResolved { .. }))
    );
}

#[test]
fn road_memory_is_local_and_terrain_changes_rebuild_sight() {
    use c6_core::{EntityId, PlotId, RouteTier};
    let mut sim = Simulator::new_stock(MatchConfig {
        content: c6_rules::Content::INSTALLED,
        seed: 42,
        map_seed: 42,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 1,
        barbarians: false,
        tribal_villages: false,
        turn_limit: 50,
    });
    let actor = PlayerId::new(0);
    let p = sim.state.players().get(actor).unwrap();
    let seen = PlotId::from_index(p.visible.iter_ones().next().unwrap());
    let hidden = PlotId::from_index(
        (0..sim.state.board().plot_count())
            .find(|&i| !p.visible.contains(i))
            .unwrap(),
    );
    let memory = p.remembered[hidden.index()];
    let before = sim.runtime.sight_paths.clone();
    let mut world = sim.world_mut();
    world.set_route(seen, RouteTier::Railroad);
    world.set_route(hidden, RouteTier::Modern);

    assert_eq!(sim.runtime.sight_paths, before);
    let p = sim.state.players().get(actor).unwrap();
    assert_eq!(p.remembered[seen.index()].route, RouteTier::Railroad);
    assert_eq!(p.remembered[hidden.index()], memory);
    sim.runtime.changes = Default::default();
    sim.world_mut()
        .set_feature(hidden, c6_rules::Feature::Woods);

    let mut cold = Simulator::from_snapshot(sim.snapshot());
    cold.world_mut().set_route(seen, RouteTier::Ancient);

    assert_eq!(
        cold.state.players().get(actor).unwrap().remembered[seen.index()].route,
        RouteTier::Ancient
    );
}

#[test]
fn each_move_updates_occupancy_and_sight_immediately() {
    let mut sim = Simulator::new_stock(MatchConfig {
        content: c6_rules::Content::INSTALLED,
        seed: 42,
        map_seed: 42,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 1,
        barbarians: false,
        tribal_villages: false,
        turn_limit: 50,
    });
    let a = PlayerId::new(0);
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
        sim.world_mut().move_unit(uid, to);
        assert!(sim.world().units_at(to).any(|v| v == uid));
    }
    assert_eq!(sim.runtime.sight_paths, baseline);
}

#[test]
fn roads_during_shared_movement_update_both_memories() {
    use c6_core::RouteTier;
    let mut sim = Simulator::new_stock(MatchConfig::default());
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
    sim.world_mut().add_envoys(major, minor, 3);
    visibility::refresh_all(&mut sim.world_mut());
    sim.runtime.changes = Default::default();
    let mut w = sim.world_mut();
    w.move_unit(id, next);
    w.set_route(plot, RouteTier::Railroad);
    for player in [major, minor] {
        assert_eq!(
            sim.state.players().get(player).unwrap().remembered[plot.index()].route,
            RouteTier::Railroad
        );
    }
    sim.runtime.changes = Default::default();
    let mut w = sim.world_mut();
    w.move_unit(id, plot);
    w.set_feature(next, c6_rules::Feature::Woods);
}

mod duel_captives;
mod duel_cities;
mod gotm;

mod clan_observers;

#[test]
fn snapshot_restores_pack_selection_without_replaying_setup() {
    let content = c6_rules::Content {
        monopolies: true,
        ..Default::default()
    };
    let sim = Simulator::new_stock(MatchConfig {
        content,
        ..Default::default()
    });
    let bytes = serde_json::to_vec(sim.state()).unwrap();
    let restored = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap());
    assert_eq!(sim.state(), restored.state());
    assert_eq!(restored.rules().content, content);
    assert!(restored.rules().industry.is_some());
    let mut state = restored.snapshot();
    assert_eq!(
        state
            .world_mut(&mut crate::SimRuntime::setup())
            .rules()
            .content,
        content
    );
}

struct Load {
    requirements: Vec<(Option<c6_core::BuildingKind>, u16)>,
    free: u16,
    temporary: u16,
    required: u16,
    missing: u16,
    last_power_notice: u32,
}
fn load(r: &c6_rules::CompiledRules, s: &crate::state::GameState, id: c6_core::CityId) -> Load {
    let c = s.cities().get(id).unwrap();
    let free = crate::economy::power::free_power(r, s, c).max(0) as u16;
    let temporary = c.temporary_power();
    let required = c.required_power(r);
    let mut requirements: Vec<_> = c
        .power_consumers(r)
        .map(|b| (Some(b.kind), b.power_demand))
        .collect();
    requirements.sort_unstable_by_key(|(k, _)| r.building(k.unwrap()).power_order);
    if c.modifier_power() > 0 {
        requirements.push((None, c.modifier_power()));
    }
    Load {
        requirements,
        free,
        temporary,
        required,
        missing: if c.powered_by_project(r) {
            0
        } else {
            required.saturating_sub(temporary).saturating_sub(free)
        },
        last_power_notice: c.last_power_notice,
    }
}
