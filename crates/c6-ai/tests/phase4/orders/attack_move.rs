use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn encounter(kind: UnitKind, x: u32) -> (Simulator, (UnitId, UnitId)) {
    let ids = stock_rules().1;
    scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, ids.settler, 1);
        spawn(w, B, ids.settler, 20);
        w.set_war(A, B, true);
        (spawn(w, A, kind, 5), spawn(w, B, ids.warrior, x))
    })
}

#[test]
fn attack_move_uses_live_melee_after_the_approach_and_only_the_final_edge() {
    let (mut sim, (unit, enemy)) = encounter(stock_rules().1.horseman, 7);
    let destination = plot(7);
    let v = view(&sim);
    let mut q = v.spatial_queries();
    assert!(q.route(unit, destination).is_none());
    let path = q
        .ordered(unit, destination, MovePolicy::PREVIEW, None)
        .unwrap();
    assert_eq!(
        path.iter().map(|a| a.plot).collect::<Vec<_>>(),
        vec![plot(6), destination]
    );
    let mut direct = restore(&sim);
    issue(&mut direct, MoveUnit { unit, to: plot(6) });
    attack(&mut direct, unit, 7);
    let report = sim
        .execute(A, Command::Movement(AttackMove { unit, destination }))
        .unwrap();
    assert!(matches!(report.events.first(),Some(GameEvent::UnitMoved{to,..}) if *to==plot(6)));
    assert!(report.events.iter().any(
        |e| matches!(e,GameEvent::CombatResolved{target_plot,..} if *target_plot==destination)
    ));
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
    let (initial, (unit, enemy)) = encounter(stock_rules().1.warrior, 7);
    let mut state = initial.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(unit, |u| u.movement = MovementPoints::ONE);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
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
        u.standing_order,
        StandingOrder::MoveTo {
            destination: plot(7),
            allow_attack: true
        }
    );
    let mut restored = restore(&sim);
    next(&mut restored);
    assert_eq!(view(&restored).own_unit(unit).unwrap().plot, plot(6));
    assert!(view(&restored).ready_to_move(unit));
    assert_eq!(restored.state().units().get(enemy).unwrap().hp, 100);
}

#[test]
fn unknown_destination_drops_attack_permission_before_a_held_order_is_saved() {
    let (sim, (unit, enemy)) = encounter(stock_rules().1.warrior, 10);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
    let mut game = Simulator::from_snapshot(state).with_runtime_verification(true);
    let destination = plot(10);
    let v = view(&game);
    assert!(!v.is_visible(destination));
    assert!(
        v.spatial_queries()
            .ordered(unit, destination, MovePolicy::PREVIEW, None)
            .is_none()
    );
    issue(&mut game, AttackMove { unit, destination });
    assert_eq!(
        view(&game).own_unit(unit).unwrap().standing_order,
        StandingOrder::HeldMoveTo {
            destination,
            allow_attack: false
        }
    );
    let mut resumed = restore(&game);
    next(&mut resumed);
    next(&mut resumed);
    assert_eq!(resumed.state().units().get(enemy).unwrap().hp, 100);
    assert!(!view(&resumed).can_cancel(unit));
}

#[test]
fn initial_move_update_wakes_formation_even_when_no_path_exists() {
    let ids = stock_rules().1;
    let (mut sim, (unit, partner)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, ids.settler, 1);
        spawn(w, B, ids.settler, 20);
        let guard = spawn(w, A, ids.warrior, 5);
        let builder = spawn(w, A, ids.builder, 5);
        w.link_escort(guard, builder);
        w.edit_unit(builder, |u| u.standing_order = StandingOrder::Sleep);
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
    assert!(view(&sim).ready_to_move(partner));
    assert_eq!(view(&sim).own_unit(unit).unwrap().plot, plot(5));
}

#[test]
fn allied_primary_occupants_are_transit_only_and_cannot_receive_a_stale_attack_move() {
    use c6_sim::state::diplomacy::{Deal, Terms};
    let i = stock_rules().1;
    for kind in [i.builder, i.battering_ram, i.warrior] {
        let (mut sim, (unit, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            spawn(w, A, i.settler, 1);
            spawn(w, B, i.settler, 20);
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
            let unit = spawn(w, A, i.horseman, 5);
            w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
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
        let mut q = v.spatial_queries();
        assert!(
            q.ordered(unit, plot(6), MovePolicy::PREVIEW, None)
                .is_none()
        );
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
    let i = stock_rules().1;
    let (mut sim, (unit, enemy)) = encounter(i.warrior, 6);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
    sim = Simulator::from_snapshot(state).with_runtime_verification(true);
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
    let replacement = spawn(&mut w, B, i.swordsman, 6);
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut branch = restore(&sim);
    for sim in [&mut sim, &mut branch] {
        sim.execute(B, Command::EndTurn).unwrap();
        let v = view(sim);
        assert!(v.ready_to_move(unit));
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
