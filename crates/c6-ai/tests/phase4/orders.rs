use super::*;
use MovementOrder::*;
use c6_core::{PromotionKind, UnitKind};
use c6_sim::state::game::Waypoint;

fn fresh() -> (Simulator, UnitId) {
    scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        spawn(w, A, UnitKind::Warrior, 5)
    })
}

fn issue(s: &mut Simulator, m: MovementOrder) {
    s.execute(A, Command::Movement(m)).unwrap();
}
fn view(s: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(s, A).unwrap()
}
fn restore(s: &Simulator) -> Simulator {
    Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(s.state()).unwrap()).unwrap())
}
fn next(s: &mut Simulator) {
    for p in [A, B] {
        s.execute(p, Command::EndTurn).unwrap();
    }
}

#[test]
fn cancel_removes_the_path_without_restore_spending_or_revealing() {
    let (mut sim, unit) = fresh();
    issue(
        &mut sim,
        MoveTo {
            unit,
            destination: plot(11),
        },
    );
    let before = *view(&sim).own_unit(unit).unwrap();
    assert!(before.movement.is_zero() && before.has_pending_operation());
    assert!(
        view(&sim).can_cancel(unit)
            && !c6_sim::movement::orders::can_wake(sim.state(), view(&sim).actor(), unit)
    );
    let foreign = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(
        !foreign.can_cancel(unit)
            && !c6_sim::movement::orders::can_wake(sim.state(), B, unit)
            && !c6_sim::movement::orders::ready_to_move(sim.state(), B, unit)
    );
    assert!(!foreign.can_queue_move_to(unit, plot(10)));
    let mut game = restore(&sim);
    issue(&mut game, Cancel { unit });
    assert_eq!(
        view(&game).own_unit(unit),
        Some(&Unit {
            standing_order: StandingOrder::None,
            avoid_capture: false,
            ..before
        })
    );
    assert!(!view(&game).can_cancel(unit));
    assert_eq!(
        view(&game).player().discovered,
        view(&sim).player().discovered
    );
    let mut state = game.snapshot();
    assert!(
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .take_waypoints(unit)
            .is_empty()
    );
    assert!(game.execute(A, Command::Movement(Cancel { unit })).is_err());
    next(&mut game);
    assert_eq!(view(&game).own_unit(unit).unwrap().plot, before.plot);
    assert!(c6_sim::movement::orders::ready_to_move(
        game.state(),
        view(&game).actor(),
        unit
    ));
}

#[test]
fn hold_and_operation_are_separate_even_for_a_saved_route() {
    let (mut sim, unit) = fresh();
    issue(&mut sim, MoveUnit { unit, to: plot(6) });
    issue(&mut sim, MoveUnit { unit, to: plot(7) });
    assert!(!view(&sim).can_queue_move_to(unit, plot(7)));
    issue(
        &mut sim,
        MoveVia {
            unit,
            via: vec![plot(8)],
            destination: plot(9),
        },
    );
    assert!(
        view(&sim).can_cancel(unit)
            && c6_sim::movement::orders::can_wake(sim.state(), view(&sim).actor(), unit)
    );
    let mut cancel = restore(&sim);
    issue(&mut cancel, Cancel { unit });
    assert!(
        c6_sim::movement::orders::can_wake(cancel.state(), view(&cancel).actor(), unit)
            && !view(&cancel).can_cancel(unit)
    );
    issue(&mut cancel, Wake { unit });
    assert!(!c6_sim::movement::orders::ready_to_move(
        cancel.state(),
        view(&cancel).actor(),
        unit
    ));
    let mut wake = restore(&sim);
    issue(&mut wake, Wake { unit });
    assert_eq!(wake.state(), cancel.state());
    next(&mut wake);
    next(&mut sim);
    assert_eq!(view(&wake).own_unit(unit).unwrap().plot, plot(7));
    assert_eq!(view(&sim).own_unit(unit).unwrap().plot, plot(9));
}

#[test]
fn fortify_finishes_before_the_opponent_can_attack() {
    let (mut sim, (guard, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        w.set_war(A, B, true);
        (
            spawn(w, A, UnitKind::Warrior, 5),
            spawn(w, B, UnitKind::Warrior, 6),
        )
    });
    let base = view(&sim)
        .own_unit(guard)
        .and_then(|u| view(&sim).forecast_return_at(guard, enemy, u.plot))
        .unwrap()
        .defender_strength;
    issue(&mut sim, FortifyUnit { unit: guard });
    let before = *view(&sim).own_unit(guard).unwrap();
    assert_eq!(before.fortified_turns, 1);
    assert!(before.has_pending_operation());
    let mut saved = restore(&sim);
    saved.execute(A, Command::EndTurn).unwrap();
    let u = saved.state().units().get(guard).unwrap();
    assert_eq!(
        (u.hp, u.movement, u.attacks_remaining),
        (100, before.movement, 1)
    );
    assert_eq!(u.fortified_turns, 2);
    assert!(u.is_waiting() && !u.has_pending_operation());
    let attack = PlayerView::from_simulator(&saved, B)
        .unwrap()
        .projected_attack(enemy, AttackMode::Melee, u.plot)
        .unwrap();
    assert_eq!(attack.forecast.defender_strength, base + 6);
}

#[test]
fn fortify_pending_then_sentry_wakes_without_dropping_defense() {
    let (mut sim, unit) = fresh();
    let moves = view(&sim).own_unit(unit).unwrap().movement;
    issue(&mut sim, FortifyUnit { unit });
    let u = view(&sim).own_unit(unit).unwrap();
    assert_eq!(
        (u.fortified_turns, u.movement, u.acted_this_turn),
        (1, moves, false)
    );
    assert!(
        view(&sim).can_cancel(unit)
            && !c6_sim::movement::orders::can_wake(sim.state(), view(&sim).actor(), unit)
    );
    let mut cancel = restore(&sim);
    issue(&mut cancel, Cancel { unit });
    assert!(c6_sim::movement::orders::ready_to_move(
        cancel.state(),
        view(&cancel).actor(),
        unit
    ));
    next(&mut cancel);
    assert_eq!(view(&cancel).own_unit(unit).unwrap().fortified_turns, 1);
    next(&mut sim);
    assert_eq!(view(&sim).own_unit(unit).unwrap().fortified_turns, 2);
    assert!(
        !view(&sim).can_cancel(unit)
            && c6_sim::movement::orders::can_wake(sim.state(), view(&sim).actor(), unit)
            && !view(&sim).can_fortify(unit)
    );
    issue(&mut sim, Wake { unit });
    assert_eq!(view(&sim).own_unit(unit).unwrap().fortified_turns, 2);
    issue(&mut sim, MoveUnit { unit, to: plot(6) });
    assert_eq!(view(&sim).own_unit(unit).unwrap().fortified_turns, 0);
    issue(&mut sim, FortifyUnit { unit });
    assert_eq!(view(&sim).own_unit(unit).unwrap().fortified_turns, 0);
    next(&mut sim);
    assert_eq!(view(&sim).own_unit(unit).unwrap().fortified_turns, 1);
}

#[test]
fn clear_disposes_the_shared_path_but_only_the_issuer_loses_its_destination() {
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        let guard = spawn(w, A, UnitKind::Warrior, 5);
        let charge = spawn(w, A, UnitKind::Builder, 5);
        w.link_escort(guard, charge);
        for (unit, x) in [(guard, 10), (charge, 11)] {
            {
                w.set_unit_standing_order(
                    unit,
                    StandingOrder::MoveTo {
                        destination: plot(x),
                        allow_attack: false,
                    },
                )
            };
            w.set_waypoints(
                unit,
                vec![Waypoint {
                    unseen: false,
                    plot: plot(x),
                    turn: 2,
                    tunnel: false,
                }],
            );
        }
        w.set_unit_xp(guard, 15);
        (guard, charge)
    });
    assert!(view(&sim).iter_legal_promotions(guard).next().is_none());
    issue(&mut sim, Cancel { unit: guard });
    let v = view(&sim);
    assert!(
        v.can_cancel(charge)
            && !c6_sim::movement::orders::ready_to_move(sim.state(), v.actor(), guard)
    );
    assert_eq!(v.formation_members(guard).unwrap().count(), 2);
    assert!(
        v.iter_legal_promotions(guard)
            .collect::<Vec<_>>()
            .contains(&PromotionKind::Battlecry)
    );
    let mut state = sim.snapshot();
    for id in [guard, charge] {
        assert!(
            state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .take_waypoints(id)
                .is_empty()
        );
    }
    issue(&mut sim, Cancel { unit: charge });
    assert!(c6_sim::movement::orders::ready_to_move(
        sim.state(),
        view(&sim).actor(),
        guard
    ));
    issue(&mut sim, Sleep { unit: charge });
    assert!(!c6_sim::movement::orders::ready_to_move(
        sim.state(),
        view(&sim).actor(),
        guard
    ));
    issue(&mut sim, Wake { unit: charge });
    sim.execute(
        A,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: guard,
            promotion: PromotionKind::Battlecry,
        }),
    )
    .unwrap();
    let v = view(&sim);
    assert!(!c6_sim::movement::orders::ready_to_move(
        sim.state(),
        v.actor(),
        charge
    ));
    assert_eq!(
        v.own_unit(charge).unwrap().movement,
        MovementPoints::from_whole(2)
    );
    assert_eq!(v.formation_members(guard).unwrap().count(), 2);
}

#[test]
fn healing_order_finishes_on_full_health_and_cannot_be_started_by_a_civilian() {
    let (sim, unit) = fresh();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_unit_hp(unit, 99);
    let builder = spawn(&mut w, A, UnitKind::Builder, 5);
    let mut sim = Simulator::from_snapshot(state);
    let v = view(&sim);
    assert!(
        c6_sim::movement::orders::can_heal(sim.world(), v.actor(), unit)
            && !c6_sim::movement::orders::can_sleep(sim.world(), v.actor(), unit)
    );
    assert!(
        !c6_sim::movement::orders::can_heal(sim.world(), v.actor(), builder)
            && !v.can_fortify(builder)
            && c6_sim::movement::orders::can_sleep(sim.world(), v.actor(), builder)
    );
    issue(&mut sim, FortifyUntilHealed { unit });
    assert!(view(&sim).can_cancel(unit));
    next(&mut sim);
    let u = view(&sim).own_unit(unit).unwrap();
    assert_eq!(
        (u.hp, u.fortified_turns, u.standing_order),
        (100, 2, StandingOrder::None)
    );
}

#[test]
fn skip_and_sleep_are_waiting_and_explore_is_a_pending_operation() {
    let (mut sim, (builder, scout)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        {
            w.set_human_difficulty(A, Some(c6_rules::Difficulty::Prince))
        };
        let scout = spawn(w, A, UnitKind::Scout, 8);
        {
            w.set_unit_standing_order(scout, StandingOrder::AutomateExploration)
        };
        (spawn(w, A, UnitKind::Builder, 4), scout)
    });
    let v = view(&sim);
    assert!(
        !c6_sim::movement::orders::can_wake(sim.state(), v.actor(), scout)
            && v.can_cancel(scout)
            && !c6_sim::movement::orders::ready_to_move(sim.state(), v.actor(), scout)
    );
    for cmd in [SkipUnit { unit: builder }, Sleep { unit: builder }] {
        issue(&mut sim, cmd);
        let v = view(&sim);
        assert!(
            c6_sim::movement::orders::can_wake(sim.state(), v.actor(), builder)
                && !v.can_skip(builder)
                && !v.can_cancel(builder)
        );
        issue(&mut sim, Wake { unit: builder });
        assert!(c6_sim::movement::orders::ready_to_move(
            sim.state(),
            view(&sim).actor(),
            builder
        ));
    }
}

#[test]
fn cancellation_unlocks_sight_promotion_only_after_the_order_is_cleared() {
    let r = stock_rules();
    let key = |name| r.promotions.iter().find(|p| p.key == name).unwrap().kind;
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        let unit = spawn(w, A, UnitKind::Scout, 5);
        {
            w.grant_unit_promotion(unit, key("ranger").index());
            w.grant_unit_promotion(unit, key("sentry").index());
            w.set_unit_level(unit, 2);
            w.set_unit_xp(unit, 90);
        };
        unit
    });
    issue(&mut sim, FortifyUnit { unit });
    let promote = Command::Unit(UnitOrder::PromoteUnit {
        unit,
        promotion: key("spyglass"),
    });
    assert!(sim.execute(A, promote.clone()).is_err());
    issue(&mut sim, Cancel { unit });
    assert!(!view(&sim).is_visible(plot(8)));
    sim.execute(A, promote).unwrap();
    assert!(view(&sim).is_visible(plot(8)));
    assert!(
        restore(&sim)
            .state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(8).index())
    );
}

#[path = "orders/alert.rs"]
mod alert;

#[path = "orders/explore.rs"]
mod explore;

#[path = "orders/repair.rs"]
mod repair;

#[path = "orders/attack_move.rs"]
mod attack_move;

#[path = "orders/conquest.rs"]
mod conquest;
#[path = "orders/destination.rs"]
mod destination;
#[path = "orders/turn_review.rs"]
mod turn_review;

#[path = "orders/ranged_operations.rs"]
mod ranged_operations;

#[path = "orders/crossings.rs"]
mod crossings;
#[path = "orders/operation_queue.rs"]
mod operation_queue;

#[test]
fn healing_order_held_without_moves_can_be_cancelled_before_automation() {
    let (sim, unit) = fresh();
    let mut s = sim.snapshot();
    {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_hp(unit, 60);
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_movement(unit, MovementPoints::ZERO);
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_eligible_to_heal(unit, false);
    };
    let mut sim = Simulator::from_snapshot(s);
    issue(&mut sim, FortifyUntilHealed { unit });
    assert!(c6_sim::movement::orders::can_wake(
        sim.state(),
        view(&sim).actor(),
        unit
    ));
    next(&mut sim);
    let u = view(&sim).own_unit(unit).unwrap();
    assert_eq!((u.hp, u.fortified_turns), (60, 0));
    assert!(
        view(&sim).can_cancel(unit)
            && !c6_sim::movement::orders::can_wake(sim.state(), view(&sim).actor(), unit)
    );
    let mut saved = restore(&sim);
    issue(&mut sim, Cancel { unit });
    for (game, turns) in [(&mut sim, 0), (&mut saved, 1)] {
        game.execute(A, Command::EndTurn).unwrap();
        assert_eq!(
            game.state().units().get(unit).unwrap().fortified_turns,
            turns
        );
    }
}
