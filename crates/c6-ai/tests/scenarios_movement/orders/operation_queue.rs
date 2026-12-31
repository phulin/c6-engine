use super::*;
use c6_core::UnitKind;

#[test]
fn unit_target_operations_check_coordinates_without_pathing_or_requiring_sight() {
    let (mut game, (unit, other, hidden)) = scenario(&[PlayerKind::Major; 2], |w| {
        let other = spawn(w, A, UnitKind::Settler, 1);
        let hidden = spawn(w, B, UnitKind::Settler, 20);
        (spawn(w, A, UnitKind::Warrior, 5), other, hidden)
    });
    let before = *view(&game).own_unit(unit).unwrap();
    assert!(c6_sim::movement::orders::can_target_unit(
        game.state(),
        view(&game).actor(),
        unit,
        other,
        false,
    ));
    assert!(!c6_sim::movement::orders::can_target_unit(
        game.state(),
        view(&game).actor(),
        unit,
        unit,
        false,
    ));
    assert!(c6_sim::movement::orders::can_target_unit(
        game.state(),
        view(&game).actor(),
        unit,
        unit,
        true,
    ));
    // WaitFor::CanStart ignores the ID. MoveToUnit::CanStart needs
    // a target at a different location, even outside visibility.
    assert!(!view(&game).is_visible(plot(20)));
    for target in [hidden, UnitId::NONE] {
        for (order, starts) in [
            (MoveToUnit { unit, target }, target == hidden),
            (WaitFor { unit, target }, true),
        ] {
            let snapshot = game.snapshot();
            assert_eq!(
                game.submit_operation(A, Command::Movement(order)).unwrap(),
                starts
            );
            assert_eq!(game.state(), &snapshot);
        }
    }
    issue(
        &mut game,
        MoveToUnit {
            unit,
            target: other,
        },
    );
    issue(
        &mut game,
        WaitFor {
            unit,
            target: other,
        },
    );
    assert_eq!(view(&game).own_unit(unit), Some(&before));
    issue(
        &mut game,
        MoveTo {
            unit,
            destination: plot(10),
        },
    );
    let stop = view(&game).own_unit(unit).unwrap().plot;
    issue(
        &mut game,
        MoveToUnit {
            unit,
            target: other,
        },
    );
    assert!(matches!(
        view(&game).own_unit(unit).unwrap().orders,
        UnitOrders {
            operation: Some(c6_sim::state::Operation::Held(
                c6_sim::state::UnitOperation::MoveToUnit { .. }
            )),
            ..
        }
    ));
    assert!(
        view(&game).can_cancel(unit)
            && c6_sim::movement::orders::can_wake(game.state(), view(&game).actor(), unit)
    );
    let mut replay = restore(&game);
    issue(
        &mut game,
        WaitFor {
            unit,
            target: other,
        },
    );
    issue(
        &mut replay,
        WaitFor {
            unit,
            target: other,
        },
    );
    assert_eq!(game.state(), replay.state());
    assert!(matches!(
        view(&game).own_unit(unit).unwrap().orders,
        UnitOrders {
            operation: Some(c6_sim::state::Operation::Held(
                c6_sim::state::UnitOperation::WaitFor { .. }
            )),
            ..
        }
    ));
    let mut replay = restore(&game);
    next(&mut replay);
    next(&mut game);
    assert_eq!(game.state(), replay.state());
    assert_eq!(view(&game).own_unit(unit).unwrap().plot, stop);
    assert!(c6_sim::movement::orders::ready_to_move(
        game.state(),
        view(&game).actor(),
        unit
    ));
}

#[test]
fn resuming_the_first_escort_route_clears_the_partners_held_move() {
    let (mut game, (unit, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        let unit = spawn(w, A, UnitKind::Warrior, 5);
        let other = spawn(w, A, UnitKind::Builder, 5);
        w.link_escort(unit, other);
        (unit, other)
    });
    issue(
        &mut game,
        MoveTo {
            unit,
            destination: plot(8),
        },
    );
    assert_eq!(view(&game).own_unit(unit).unwrap().plot, plot(7));
    issue(
        &mut game,
        MoveTo {
            unit: other,
            destination: plot(9),
        },
    );
    // With no movement left, both destinations survive until activation.
    for id in [unit, other] {
        assert!(view(&game).own_unit(id).unwrap().has_pending_operation());
    }
    let mut replay = restore(&game);
    next(&mut game);
    next(&mut replay);
    assert_eq!(game.state(), replay.state());
    for id in [unit, other] {
        let u = view(&game).own_unit(id).unwrap();
        assert_eq!(u.plot, plot(8));
        assert!(!u.has_pending_operation());
    }
}

#[test]
fn a_builder_operation_replaces_its_route_without_waking_the_escort() {
    let (mut game, (unit, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 18);
        let unit = spawn(w, A, UnitKind::Builder, 4);
        let other = spawn(w, A, UnitKind::Warrior, 4);
        w.link_escort(other, unit);
        w.set_improvement_by(plot(4), c6_core::ImprovementKind::Farm, Some(A));
        w.set_improvement_pillaged(plot(4), true);
        w.set_unit_orders(
            unit,
            UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
                destination: plot(6),
                mode: c6_sim::state::MoveMode::Ordinary,
            }),
        );
        w.set_unit_orders(other, UnitOrders::SLEEP);
        (unit, other)
    });
    let mut replay = restore(&game);
    let order = Command::Unit(UnitOrder::BuilderAction {
        builder: unit,
        action: c6_sim::BuilderAction::RepairImprovement,
    });
    assert_eq!(
        game.execute(A, order.clone()).unwrap(),
        replay.execute(A, order).unwrap()
    );
    assert_eq!(game.state(), replay.state());
    assert!(!view(&game).own_unit(unit).unwrap().has_pending_operation());
    assert_eq!(
        view(&game).own_unit(other).unwrap().orders,
        UnitOrders::SLEEP
    );
}

#[test]
fn spent_engineer_finishes_a_route_in_start_and_retains_only_the_hold() {
    let (mut game, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 20);
        spawn(w, A, UnitKind::MilitaryEngineer, 4)
    });
    issue(
        &mut game,
        MoveTo {
            unit,
            destination: plot(10),
        },
    );
    let before = *view(&game).own_unit(unit).unwrap();
    assert!(before.has_pending_operation() && before.movement.is_zero());
    let tier = c6_sim::economy::routes::prepare(game.state(), view(&game).actor(), unit)
        .map(|plan| plan.tier)
        .unwrap();
    let mut replay = restore(&game);
    let command = Command::Unit(UnitOrder::BuildRoute { engineer: unit });
    assert_eq!(
        game.execute(A, command.clone()).unwrap(),
        replay.execute(A, command).unwrap()
    );
    assert_eq!(game.state(), replay.state());
    assert_eq!(game.state().board().route_tier(before.plot), tier);
    assert!(
        c6_sim::movement::orders::can_wake(game.state(), view(&game).actor(), unit)
            && !view(&game).can_cancel(unit)
    );
    assert_eq!(
        view(&game).own_unit(unit).unwrap().charges,
        before.charges - 1
    );
}

#[test]
fn held_move_to_a_removed_target_expires_without_using_a_replacement_id() {
    let (mut game, (unit, target)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        let target = spawn(w, A, UnitKind::Scout, 7);
        let unit = spawn(w, A, UnitKind::Warrior, 5);
        w.set_unit_movement(unit, MovementPoints::ZERO);
        (unit, target)
    });
    issue(&mut game, MoveToUnit { unit, target });
    game.execute(A, Command::Unit(UnitOrder::Delete { unit: target }))
        .unwrap();
    let mut replay = restore(&game);
    next(&mut replay);
    next(&mut game);
    assert_eq!(game.state(), replay.state());
    assert!(c6_sim::movement::orders::ready_to_move(
        game.state(),
        view(&game).actor(),
        unit
    ));
    assert_eq!(view(&game).own_unit(unit).unwrap().plot, plot(5));
}
