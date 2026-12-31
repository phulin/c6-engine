use super::*;
use c6_core::UnitKind;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn encounter(kind: UnitKind, x: u32) -> (Simulator, (UnitId, UnitId)) {
    scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        w.set_war(A, B, true);
        (spawn(w, A, kind, 5), spawn(w, B, UnitKind::Warrior, x))
    })
}

#[test]
fn attack_move_uses_live_melee_after_the_approach_and_only_the_final_edge() {
    let (mut sim, (unit, enemy)) = encounter(UnitKind::Horseman, 7);
    let destination = plot(7);
    let v = view(&sim);
    let mut q = v.spatial_queries(Default::default());
    assert!(q.route(unit, destination).is_none());
    let path = q.ordered(unit, destination, MovePolicy::PREVIEW).unwrap();
    assert_eq!(
        path.iter().map(|a| a.plot).collect::<Vec<_>>(),
        vec![plot(6), destination]
    );
    let mut direct = restore(&sim);
    issue(&mut direct, MoveUnit { unit, to: plot(6) });
    attack(&mut direct, unit, 7);
    sim.execute(A, Command::Movement(AttackMove { unit, destination }))
        .unwrap();

    assert_eq!(
        sim.state().units().get(enemy),
        direct.state().units().get(enemy)
    );
    assert_eq!(view(&sim).own_unit(unit), view(&direct).own_unit(unit));
    assert!(!view(&sim).can_cancel(unit));
}

#[test]
fn automatic_continuation_does_not_attack_a_visible_target() {
    // Exhaust the attacker's individual balance on approach. A ZoC
    // movement lock alone would still allow a same-turn attack.
    let (initial, (unit, enemy)) = encounter(UnitKind::Warrior, 7);
    let mut state = initial.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_unit_movement(unit, MovementPoints::ONE);
    let mut sim = Simulator::from_snapshot(state);
    issue(
        &mut sim,
        AttackMove {
            unit,
            destination: plot(7),
        },
    );
    let u = view(&sim).own_unit(unit).unwrap();
    assert_eq!(u.plot, plot(6));
    assert!(u.movement.is_zero());
    assert_eq!(
        u.orders,
        UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
            destination: plot(7),
            mode: c6_sim::state::MoveMode::Attack
        })
    );
    let mut restored = restore(&sim);
    next(&mut restored);
    assert_eq!(view(&restored).own_unit(unit).unwrap().plot, plot(6));
    assert!(c6_sim::movement::orders::ready_to_move(
        restored.state(),
        view(&restored).actor(),
        unit
    ));
    assert_eq!(restored.state().units().get(enemy).unwrap().hp, 100);
}

#[test]
fn unknown_destination_drops_attack_permission_before_a_held_order_is_saved() {
    let (sim, (unit, enemy)) = encounter(UnitKind::Warrior, 10);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_unit_movement(unit, MovementPoints::ZERO);
    let mut game = Simulator::from_snapshot(state);
    let destination = plot(10);
    let v = view(&game);
    assert!(!v.is_visible(destination));
    assert!(
        v.spatial_queries(Default::default())
            .ordered(unit, destination, MovePolicy::PREVIEW)
            .is_none()
    );
    issue(&mut game, AttackMove { unit, destination });
    assert_eq!(
        view(&game).own_unit(unit).unwrap().orders,
        UnitOrders::held(c6_sim::state::UnitOperation::MoveTo {
            destination,
            mode: c6_sim::state::MoveMode::Ordinary
        })
    );
    let mut resumed = restore(&game);
    next(&mut resumed);
    next(&mut resumed);
    assert_eq!(resumed.state().units().get(enemy).unwrap().hp, 100);
    assert!(!view(&resumed).can_cancel(unit));
}

#[test]
fn initial_move_update_wakes_formation_even_when_no_path_exists() {
    let (mut sim, (unit, partner)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        let guard = spawn(w, A, UnitKind::Warrior, 5);
        let builder = spawn(w, A, UnitKind::Builder, 5);
        w.link_escort(guard, builder);
        w.set_unit_orders(builder, UnitOrders::SLEEP);
        w.set_terrain(plot(6), Terrain::Mountain, false);
        (guard, builder)
    });
    issue(
        &mut sim,
        MoveTo {
            unit,
            destination: plot(6),
        },
    );
    assert!(c6_sim::movement::orders::ready_to_move(
        sim.state(),
        view(&sim).actor(),
        partner
    ));
    assert_eq!(view(&sim).own_unit(unit).unwrap().plot, plot(5));
}

#[test]
fn allied_primary_occupants_are_transit_only_and_cannot_receive_a_stale_attack_move() {
    use c6_sim::state::diplomacy::{Deal, Terms};
    for kind in [UnitKind::Builder, UnitKind::BatteringRam, UnitKind::Warrior] {
        let (mut sim, (unit, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 20);
            w.set_met(A, B);
            w.add_deal(Deal {
                from: A,
                to: B,
                active: true,
                expires: 20,
                terms: Terms {
                    alliance: Some(c6_rules::Alliance::Economic),
                    ..Default::default()
                },
            });
            let other = spawn(w, B, kind, 6);
            let unit = spawn(w, A, UnitKind::Horseman, 5);
            w.set_unit_movement(unit, MovementPoints::ZERO);
            (unit, other)
        });
        issue(
            &mut sim,
            AttackMove {
                unit,
                destination: plot(6),
            },
        );
        let mut branch = restore(&sim);
        next(&mut branch);
        let v = view(&branch);
        assert_eq!(v.own_unit(unit).unwrap().plot, plot(5));
        assert!(!v.can_step(unit, plot(6)));
        assert!(!v.can_cancel(unit));
        let mut q = v.spatial_queries(Default::default());
        assert!(q.ordered(unit, plot(6), MovePolicy::PREVIEW).is_none());
        assert!(q.route(unit, plot(6)).is_none());
        issue(
            &mut branch,
            MoveVia {
                unit,
                via: vec![plot(6)],
                destination: plot(7),
            },
        );
        assert_eq!(view(&branch).own_unit(unit).unwrap().plot, plot(7));
        assert_eq!(branch.state().units().get(other).unwrap().hp, 100);
    }
}

#[test]
fn held_melee_order_wakes_against_a_new_defender_without_spending_the_attack() {
    let (mut sim, (unit, enemy)) = encounter(UnitKind::Warrior, 6);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_unit_movement(unit, MovementPoints::ZERO);
    sim = Simulator::from_snapshot(state);
    issue(
        &mut sim,
        AttackMove {
            unit,
            destination: plot(6),
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.move_unit(enemy, plot(7));
    let replacement = spawn(&mut w, B, UnitKind::Swordsman, 6);
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    let mut branch = restore(&sim);
    for sim in [&mut sim, &mut branch] {
        sim.execute(B, Command::EndTurn).unwrap();
        let v = view(sim);
        assert!(c6_sim::movement::orders::ready_to_move(
            sim.state(),
            v.actor(),
            unit
        ));
        assert_eq!(v.own_unit(unit).unwrap().attacks_remaining, 1);
        assert_eq!(sim.state().units().get(replacement).unwrap().hp, 100);
        assert_eq!(sim.state().units().get(enemy).unwrap().hp, 100);
        issue(
            sim,
            AttackMove {
                unit,
                destination: plot(6),
            },
        );
        assert!(sim.state().units().get(replacement).unwrap().hp < 100);
    }
    assert_eq!(sim.state(), branch.state());
}

#[test]
fn cossack_with_movement_after_attacking_can_approach_but_cannot_strike_twice() {
    let (mut sim, (unit, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        w.set_war(A, B, true);
        let unit = spawn(w, A, UnitKind::RussianCossack, 5);
        w.set_unit_attacks_remaining(unit, 0);
        (unit, spawn(w, B, UnitKind::Warrior, 7))
    });
    let destination = plot(7);
    assert_eq!(sim.state().units().get(unit).unwrap().attacks_remaining, 0);
    assert!(
        view(&sim)
            .spatial_queries(Default::default())
            .ordered(unit, destination, MovePolicy::PREVIEW)
            .is_none_or(|route| route.last().is_some_and(|step| step.turn > 0))
    );
    issue(&mut sim, AttackMove { unit, destination });
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.plot, plot(6));
    assert_eq!(u.attacks_remaining, 0);
    assert_eq!(sim.state().units().get(enemy).unwrap().hp, 100);
    assert!(!view(&sim).can_cancel(unit));
}
