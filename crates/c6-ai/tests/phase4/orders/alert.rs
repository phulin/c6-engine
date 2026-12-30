use super::*;
use c6_core::UnitKind;

#[test]
fn alert_defends_after_moving_then_reaches_sentry_on_a_later_update() {
    let (mut game, unit) = fresh();
    assert!(
        !PlayerView::from_simulator(&game, B)
            .unwrap()
            .can_alert(unit)
    );
    issue(&mut game, MoveUnit { unit, to: plot(6) });
    issue(&mut game, Alert { unit });
    for expected in [1, 2] {
        let v = view(&game);
        let u = v.own_unit(unit).unwrap();
        assert_eq!(
            (u.fortified_turns, u.standing_order),
            (expected, StandingOrder::Alert)
        );
        assert!(v.can_cancel(unit) && !v.can_wake(unit) && !v.ready_to_move(unit));
        next(&mut game);
    }
    assert!(view(&game).can_cancel(unit) && view(&game).can_wake(unit));
    for action in [Cancel { unit }, Wake { unit }] {
        let mut restored = restore(&game);
        issue(&mut restored, action);
        assert!(view(&restored).ready_to_move(unit));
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
    assert!(view(&game).can_cancel(unit) && view(&game).can_wake(unit));
    assert_eq!(view(&game).own_unit(unit).unwrap().fortified_turns, 0);
    let mut restored = restore(&game);
    next(&mut restored);
    assert_eq!(view(&restored).own_unit(unit).unwrap().fortified_turns, 1);
    assert!(!view(&restored).can_wake(unit));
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
    assert!(view(&game).can_alert(unit));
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
    assert!(view(&restored).ready_to_move(unit));
    assert!(!view(&restored).can_alert(unit));
    assert_eq!(view(&restored).own_unit(unit).unwrap().fortified_turns, 1);
    assert!(
        restored
            .execute(A, Command::Movement(Alert { unit }))
            .is_err()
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
        w.edit_unit(land, |u| u.embarked = true);
        (
            spawn(w, A, UnitKind::Galley, 5),
            land,
            spawn(w, A, UnitKind::Settler, 1),
        )
    });
    assert!(!view(&game).can_alert(land) && !view(&game).can_alert(settler));
    issue(&mut game, Alert { unit });
    next(&mut game);
    let u = view(&game).own_unit(unit).unwrap();
    assert!(u.is_on_alert() && !u.is_waiting());
    assert_eq!(u.fortified_turns, 0);
}

#[test]
fn ranged_hit_interrupts_operations_and_sentry_but_preserves_other_activities() {
    use StandingOrder as S;
    for (prior, expected) in [
        (S::Alert, S::None),
        (S::AlertSentry, S::None),
        (S::Fortify, S::None),
        (
            S::MoveTo {
                destination: plot(3),
                allow_attack: false,
            },
            S::None,
        ),
        (S::Skip, S::Skip),
        (S::Sleep, S::Sleep),
    ] {
        let (mut game, (unit, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            w.set_active_player(B);
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 20);
            let id = spawn(w, A, UnitKind::Warrior, 5);
            w.edit_unit(id, |u| {
                u.fortified_turns = 2;
                u.standing_order = prior;
            });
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
        assert_eq!(
            (u.standing_order, u.fortified_turns),
            (expected, 2),
            "{prior:?}"
        );
    }
}
