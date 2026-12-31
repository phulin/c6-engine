use super::*;
use c6_core::UnitKind;

#[test]
fn alert_defends_after_moving_then_reaches_sentry_on_a_later_update() {
    let (mut game, unit) = fresh();
    assert!(!c6_sim::movement::orders::can_alert(game.state(), B, unit));
    issue(&mut game, MoveUnit { unit, to: plot(6) });
    issue(&mut game, Alert { unit });
    for expected in [1, 2] {
        let v = view(&game);
        let u = v.own_unit(unit).unwrap();
        assert_eq!(
            (u.fortified_turns, u.orders),
            (
                expected,
                UnitOrders::active(c6_sim::state::UnitOperation::Alert)
            )
        );
        assert!(
            v.can_cancel(unit)
                && !c6_sim::movement::orders::can_wake(game.state(), v.actor(), unit)
                && !c6_sim::movement::orders::ready_to_move(game.state(), v.actor(), unit)
        );
        next(&mut game);
    }
    assert!(
        view(&game).can_cancel(unit)
            && c6_sim::movement::orders::can_wake(game.state(), view(&game).actor(), unit)
    );
    for action in [Cancel { unit }, Wake { unit }] {
        let mut restored = restore(&game);
        issue(&mut restored, action);
        assert!(c6_sim::movement::orders::ready_to_move(
            restored.state(),
            view(&restored).actor(),
            unit
        ));
        assert_eq!(view(&restored).own_unit(unit).unwrap().fortified_turns, 2);
    }
}

#[test]
fn alert_at_exhaustion_waits_without_fortifying() {
    let (mut game, unit) = fresh();
    for x in [6, 7] {
        issue(&mut game, MoveUnit { unit, to: plot(x) });
    }
    issue(&mut game, Alert { unit });
    assert!(
        view(&game).can_cancel(unit)
            && c6_sim::movement::orders::can_wake(game.state(), view(&game).actor(), unit)
    );
    assert_eq!(view(&game).own_unit(unit).unwrap().fortified_turns, 0);
    let mut restored = restore(&game);
    next(&mut restored);
    assert_eq!(view(&restored).own_unit(unit).unwrap().fortified_turns, 1);
    assert!(!c6_sim::movement::orders::can_wake(
        restored.state(),
        view(&restored).actor(),
        unit
    ));
}

#[test]
fn alert_wakes_at_turn_start_only_when_hostile_enters_own_sight() {
    let (mut game, (unit, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_war(A, B, true);
        spawn(w, A, UnitKind::Settler, 9);
        spawn(w, B, UnitKind::Settler, 20);
        (
            spawn(w, A, UnitKind::Warrior, 5),
            spawn(w, B, UnitKind::Warrior, 8),
        )
    });
    assert!(view(&game).player().visible.contains(plot(8).index()));
    assert!(c6_sim::movement::orders::can_alert(
        game.state(),
        view(&game).actor(),
        unit
    ));
    issue(&mut game, Alert { unit });
    game.execute(A, Command::EndTurn).unwrap();
    game.execute(
        B,
        Command::Movement(MoveUnit {
            unit: enemy,
            to: plot(7),
        }),
    )
    .unwrap();
    assert!(view(&game).own_unit(unit).unwrap().is_on_alert());
    let mut restored = restore(&game);
    restored.execute(B, Command::EndTurn).unwrap();
    assert!(c6_sim::movement::orders::ready_to_move(
        restored.state(),
        view(&restored).actor(),
        unit
    ));
    assert!(!c6_sim::movement::orders::can_alert(
        restored.state(),
        view(&restored).actor(),
        unit
    ));
    assert_eq!(view(&restored).own_unit(unit).unwrap().fortified_turns, 1);
    assert!(
        !restored
            .submit_operation(A, Command::Movement(Alert { unit }))
            .unwrap()
    );
}

#[test]
fn naval_alert_has_no_defense_and_rejects_embarked_and_civilian_units() {
    let (mut game, (unit, land, settler)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, B, UnitKind::Settler, 20);
        for x in [5, 6] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let land = spawn(w, A, UnitKind::Warrior, 6);
        w.set_unit_embarked(land, true);
        (
            spawn(w, A, UnitKind::Galley, 5),
            land,
            spawn(w, A, UnitKind::Settler, 1),
        )
    });
    assert!(
        !c6_sim::movement::orders::can_alert(game.state(), view(&game).actor(), land)
            && !c6_sim::movement::orders::can_alert(game.state(), view(&game).actor(), settler)
    );
    issue(&mut game, Alert { unit });
    next(&mut game);
    let u = view(&game).own_unit(unit).unwrap();
    assert!(u.is_on_alert() && !u.is_waiting());
    assert_eq!(u.fortified_turns, 0);
}

#[test]
fn ranged_hit_interrupts_operations_and_sentry_but_preserves_other_activities() {
    for (prior, expected) in [
        (
            UnitOrders::active(c6_sim::state::UnitOperation::Alert),
            UnitOrders::IDLE,
        ),
        (UnitOrders::ALERT_SENTRY, UnitOrders::IDLE),
        (
            UnitOrders::active(c6_sim::state::UnitOperation::Fortify),
            UnitOrders::IDLE,
        ),
        (
            UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
                destination: plot(3),
                mode: c6_sim::state::MoveMode::Ordinary,
            }),
            UnitOrders::IDLE,
        ),
        (UnitOrders::SKIP, UnitOrders::SKIP),
        (UnitOrders::SLEEP, UnitOrders::SLEEP),
    ] {
        let (mut game, (unit, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            w.set_active_player(B);
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 20);
            let id = spawn(w, A, UnitKind::Warrior, 5);
            w.set_unit_fortified_turns(id, 2);
            w.set_unit_orders(id, prior);
            (id, spawn(w, B, UnitKind::Archer, 7))
        });
        game.execute(
            B,
            Command::Combat(CombatOrder::Attack {
                attacker,
                plot: plot(5),
                mode: AttackMode::Ranged,
            }),
        )
        .unwrap();
        let u = view(&game).own_unit(unit).unwrap();
        assert!(u.hp < 100);
        assert_eq!((u.orders, u.fortified_turns), (expected, 2), "{prior:?}");
    }
}
