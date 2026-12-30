use super::*;
use crate::state::StandingOrder;
use crate::{Command, MovementOrder};
use c6_core::{MovementPoints, UnitId};

fn execute(sim: &mut Simulator, actor: PlayerId, order: Command) {
    let mut restored = replay(sim);
    let report = sim.execute(actor, order.clone()).unwrap();
    assert_eq!(report, restored.execute(actor, order).unwrap());
    assert_eq!(sim.state, restored.state);
    sim.runtime.verify_matches_rebuild(&sim.state).unwrap();
}

fn visible(sim: &Simulator, id: UnitId) -> bool {
    visibility::sees_unit(
        sim.rules(),
        sim.state(),
        sim.state.players().get(ROME).unwrap(),
        sim.state.units().get(id).unwrap(),
    )
}

#[test]
fn moving_target_contact_matches_one_publication_per_placement() {
    let (r, ids) = stock_rules();
    for depart_first in [false, true] {
        let (mut sim, at) = field();
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        let scout = spawn_unit(r, &mut w, ROME, ids.scout, shift(at, -3), None);
        let rival = spawn_unit(r, &mut w, CHINA, ids.warrior, shift(at, 2), None);
        let mut cold = replay(&sim);
        let mut reference = replay(&sim);
        let steps = if depart_first {
            [(rival, shift(at, 4)), (scout, at)]
        } else {
            [(scout, at), (rival, shift(at, 4))]
        };
        for (unit, to) in steps {
            for game in [&mut sim, &mut cold, &mut reference] {
                game.state
                    .world_with_rules(&game.rules, &mut game.runtime)
                    .move_unit(unit, to);
            }
        }
        for game in [&mut sim, &mut cold] {
            assert_eq!(game.state.diplomacy().has_met(ROME, CHINA), !depart_first);
            assert!(!visible(game, rival));
            assert_eq!(game.state, reference.state);
        }
    }
}

#[test]
fn first_envoy_survives_loss_of_the_moving_source() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    spawn_unit(r, &mut w, BOLOGNA, ids.warrior, at, None);
    let first = spawn_unit(r, &mut w, CHINA, ids.scout, shift(at, 4), None);
    let second = spawn_unit(r, &mut w, ROME, ids.warrior, shift(at, -4), None);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_with_rules(&game.rules, &mut game.runtime);
        w.move_unit(first, shift(at, 2));
        w.remove_unit(first);
        w.move_unit(second, shift(at, -2));
        assert_eq!(game.state.effective_envoys(CHINA, BOLOGNA), 1);
        assert_eq!(game.state.effective_envoys(ROME, BOLOGNA), 0);
        let p = game.state.players().get(CHINA).unwrap();
        assert!(p.discovered.contains(at.index()));
        assert!(!p.visible.contains(at.index()));
        // Destruction retains the moving scout's distant detection.
        assert!(p.detection.contains(at.index()));
        assert_eq!(p.remembered[at.index()].terrain, Terrain::Grassland);
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn swap_reacquires_the_vacated_outer_ring_after_a_source_free_survey() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    human(&mut w, CHINA);
    spawn_unit(r, &mut w, CHINA, ids.warrior, shift(at, -3), None);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let first = spawn_unit(r, &mut w, ROME, ids.settler, at, None);
    let second = spawn_unit(r, &mut w, ROME, ids.settler, shift(at, 1), None);
    assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
    visibility::reveal_capital(
        r,
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        CHINA,
        at,
    );
    assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
    execute(
        &mut sim,
        ROME,
        Command::Movement(MovementOrder::SwapUnits { first, second }),
    );
    assert!(sim.state.diplomacy().has_met(ROME, CHINA));
    writing(&sim.state);
}

#[test]
fn queued_detector_only_interrupts_at_the_first_legal_stop_after_hostile_transit() {
    let (r, ids) = stock_rules();
    let raider = r
        .units
        .iter()
        .find(|d| d.flags.concealed && d.sight == 2 && d.flags.detects_concealed)
        .unwrap()
        .kind;
    for hostile in [false, true] {
        let (mut sim, at) = field();
        let g = sim.state.board().geometry();
        let target = shift(at, 2);
        let mut outside = g
            .neighbors_raw(at)
            .into_iter()
            .filter(|&p| g.distance(p, target) == 3);
        let start = outside.next().unwrap();
        let stop = outside.next().unwrap();
        let end = g
            .neighbors_raw(stop)
            .into_iter()
            .find(|&p| g.distance(p, at) == 2 && g.distance(p, target) == 4)
            .unwrap();
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        human(&mut w, ROME);
        if hostile {
            w.set_war(ROME, CHINA, true);
        }
        for p in [at, target, start, stop, end, shift(at, 1)] {
            w.set_terrain(p, Terrain::Coast, false);
        }
        spawn_unit(r, &mut w, ROME, ids.galley, at, None);
        let rival = spawn_unit(r, &mut w, CHINA, raider, target, None);
        let unit = spawn_unit(r, &mut w, ROME, raider, start, None);
        w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
        assert!(!visible(&sim, rival));
        assert!(
            sim.state
                .players()
                .get(ROME)
                .unwrap()
                .visible
                .contains(target.index())
        );
        execute(
            &mut sim,
            ROME,
            Command::Movement(MovementOrder::MoveVia {
                unit,
                via: vec![at, stop],
                destination: end,
            }),
        );
        assert!(matches!(
            sim.state.units().get(unit).unwrap().standing_order,
            StandingOrder::HeldMoveTo { .. }
        ));
        let previous = sim
            .state
            .players()
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::Barbarian)
            .unwrap()
            .0;
        sim.state
            .world_with_rules(&sim.rules, &mut sim.runtime)
            .set_active_player(previous);
        execute(&mut sim, previous, Command::EndTurn);
        let waiting = sim.state.units().get(unit).unwrap();
        assert_eq!(waiting.plot, start);
        assert!(waiting.has_pending_operation());
        assert!(!visible(&sim, rival));
        execute(&mut sim, ROME, Command::ForceEndTurn);
        let mover = sim.state.units().get(unit).unwrap();
        assert_eq!(mover.plot, if hostile { stop } else { end });
        assert_eq!(mover.standing_order, StandingOrder::None);
        assert!(!mover.movement.is_zero());
        assert!(!visible(&sim, rival));
    }
}

#[test]
fn human_auto_exploration_pauses_after_a_new_promotion_then_completes_on_activation() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let tiles = sim
        .state
        .board()
        .geometry()
        .neighborhood(at, 2)
        .collect::<Vec<_>>();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    human(&mut w, ROME);
    // The east hex is the only reachable, surveyed land destination.
    let next = shift(at, 1);
    for p in tiles {
        if p != at && p != next {
            w.set_terrain(p, Terrain::Coast, false);
        }
    }
    let wonder = c6_core::NaturalWonderKind::new(0);
    w.set_natural_wonder(shift(at, 3), wonder);
    let unit = spawn_unit(r, &mut w, ROME, ids.scout, at, None);
    w.edit_unit(unit, |u| u.xp = u.xp_for_next_level() - 1);
    execute(
        &mut sim,
        ROME,
        Command::Movement(MovementOrder::AutomateExplore { unit }),
    );
    let scout = sim.state.units().get(unit).unwrap();
    assert_eq!(scout.plot, next);
    assert!(scout.can_promote() && !scout.movement.is_zero());
    assert_eq!(scout.standing_order, StandingOrder::AutomateExploration);
    assert!(sim.state().promotion_notice(ROME).next().is_none());
    let previous = sim
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    sim.state
        .world_with_rules(&sim.rules, &mut sim.runtime)
        .set_active_player(previous);
    execute(&mut sim, previous, Command::EndTurn);
    let scout = sim.state.units().get(unit).unwrap();
    assert_eq!(scout.plot, next);
    assert_eq!(scout.standing_order, StandingOrder::None);
    assert!(sim.state().promotion_notice(ROME).eq([unit]));
}

#[test]
fn escort_witness_is_the_first_member_to_place_even_when_roster_order_differs() {
    let (r, ids) = stock_rules();
    for guard_first in [true, false] {
        let (mut sim, at) = field();
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        let wonder = c6_core::NaturalWonderKind::new(0);
        w.set_natural_wonder(shift(at, 3), wonder);
        let charge = spawn_unit(r, &mut w, ROME, ids.builder, at, None);
        let guard = spawn_unit(r, &mut w, ROME, ids.scout, at, None);
        if guard_first {
            w.link_escort(guard, charge);
        } else {
            w.link_escort(charge, guard);
        }
        execute(
            &mut sim,
            ROME,
            Command::Movement(MovementOrder::MoveTo {
                unit: charge,
                destination: shift(at, 1),
            }),
        );
        for member in [guard, charge] {
            assert_eq!(sim.state.units().get(member).unwrap().plot, shift(at, 1));
        }
        assert_eq!(
            sim.state.units().get(guard).unwrap().xp,
            if guard_first { 10 } else { 0 }
        );
    }
}

#[test]
fn later_sentry_checks_the_detector_after_its_queued_move() {
    let (r, ids) = stock_rules();
    let raider = r
        .units
        .iter()
        .find(|d| d.flags.concealed && d.sight == 2 && d.flags.detects_concealed)
        .unwrap()
        .kind;
    let (mut sim, at) = field();
    let g = sim.state.board().geometry();
    let target = shift(at, 2);
    let mut flanks = g
        .neighbors_raw(at)
        .into_iter()
        .filter(|&p| g.distance(p, target) == 2);
    let near = flanks.next().unwrap();
    let far = flanks.next().unwrap();
    let start = shift(at, -1);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.set_war(ROME, CHINA, true);
    for p in [at, target, start, shift(at, 1)] {
        w.set_terrain(p, Terrain::Coast, false);
    }
    let enemy = spawn_unit(r, &mut w, CHINA, raider, target, None);
    let first = spawn_unit(r, &mut w, ROME, ids.warrior, near, None);
    let detector = spawn_unit(r, &mut w, ROME, raider, start, None);
    let last = spawn_unit(r, &mut w, ROME, ids.warrior, far, None);
    w.edit_unit(detector, |u| u.movement = MovementPoints::ZERO);
    assert!(!visible(&sim, enemy));
    for unit in [first, last] {
        execute(
            &mut sim,
            ROME,
            Command::Movement(MovementOrder::Alert { unit }),
        );
    }
    execute(
        &mut sim,
        ROME,
        Command::Movement(MovementOrder::MoveTo {
            unit: detector,
            destination: at,
        }),
    );
    let previous = sim
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    sim.state
        .world_with_rules(&sim.rules, &mut sim.runtime)
        .set_active_player(previous);
    execute(&mut sim, previous, Command::EndTurn);
    assert!(visible(&sim, enemy));
    let early = sim.state.units().get(first).unwrap();
    let late = sim.state.units().get(last).unwrap();
    assert_eq!(early.standing_order, StandingOrder::Alert);
    assert_eq!(late.standing_order, StandingOrder::None);
    assert_eq!((early.fortified_turns, late.fortified_turns), (2, 2));
}

// Standard 44, 253608. First sight of a city-state and an unnamed
// desert on the same move rolls the quest before choosing the name.
#[test]
fn city_state_contact_precedes_naming_the_revealed_tile() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let mover = spawn_unit(r, &mut w, ROME, ids.warrior, shift(at, -1), None);
    let frontier = shift(at, 2);
    spawn_unit(r, &mut w, BOLOGNA, ids.warrior, frontier, None);
    w.set_terrain(frontier, Terrain::Desert, false);
    let mut territories = vec![0; w.state().board().plot_count()];
    territories[frontier.index()] = 1;
    w.set_territories(territories, vec![c6_rules::TerritoryClass::Desert]);
    assert!(!sim.state.diplomacy().has_met(ROME, BOLOGNA));
    // The first draw selects SendTradeRoute. The second would select
    // a quest requiring another draw to choose a target.
    *sim.state
        .world_with_rules(&sim.rules, &mut sim.runtime)
        .gameplay_rng() = c6_core::StockRng::from_seed(0);
    execute(
        &mut sim,
        ROME,
        Command::Movement(MovementOrder::MoveUnit {
            unit: mover,
            to: at,
        }),
    );
    assert_eq!(
        sim.state.quest(ROME, BOLOGNA),
        Some(crate::state::quests::Quest::SendTradeRoute)
    );
    assert_eq!(
        sim.state
            .board()
            .territory(frontier)
            .unwrap()
            .name
            .unwrap()
            .1,
        ROME
    );
    assert_eq!(sim.state.rng().gameplay.call_count(), 2);
}

#[test]
fn moving_onto_a_second_continents_frontier_completes_the_new_inspiration_quest() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let mover = spawn_unit(r, &mut w, ROME, ids.warrior, shift(at, -1), None);
    let frontier = shift(at, 2);
    spawn_unit(r, &mut w, BOLOGNA, ids.warrior, frontier, None);
    let home = w.state().board().continent(
        w.state()
            .cities()
            .get(capital(w.state(), ROME))
            .unwrap()
            .plot,
    );
    let area = w
        .state()
        .board()
        .geometry()
        .neighborhood(at, 3)
        .collect::<Vec<_>>();
    for plot in area {
        w.set_continent(plot, home);
    }
    w.set_continent(frontier, home + 1);
    assert!(!sim.state.diplomacy().has_met(ROME, BOLOGNA));
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    // With six valid families seed 3 selects Inspiration. Foreign Trade
    // is the only remaining Ancient target, including on the cold path.
    for c in &r.civics {
        if c.era == c6_rules::Era::Ancient && c.has_boost && c.kind != ids.c_foreign_trade {
            w.player_mut(ROME)
                .unwrap()
                .trigger_boost(c6_rules::boosts::Reward::Inspiration(c.kind));
        }
    }
    assert!(
        !w.state()
            .players()
            .get(ROME)
            .unwrap()
            .civic_boosts
            .contains(ids.c_foreign_trade.index())
    );
    *w.gameplay_rng() = c6_core::StockRng::from_seed(3);
    execute(
        &mut sim,
        ROME,
        Command::Movement(MovementOrder::MoveUnit {
            unit: mover,
            to: at,
        }),
    );
    assert_eq!(sim.state.effective_envoys(ROME, BOLOGNA), 2);
    assert!(sim.state.quest(ROME, BOLOGNA).is_none());
    assert!(
        sim.state
            .players()
            .get(ROME)
            .unwrap()
            .civic_boosts
            .contains(ids.c_foreign_trade.index())
    );
}

mod routes;
