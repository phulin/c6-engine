use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use c6_sim::state::congress::{Emergency, EmergencyKey, EmergencyKind, Entrant, Stage};

#[test]
fn occupied_approach_cannot_stage_an_attack_even_when_movement_would_allow_transit() {
    let i = stock_rules().1;
    for blocker in [A, B, C] {
        let (sim, unit) = scenario(&[PlayerKind::Major; 3], |w| {
            w.set_war(A, B, true);
            let unit = spawn(w, A, i.horseman, 5);
            spawn(w, blocker, i.warrior, 6);
            spawn(w, B, i.warrior, 7);
            for p in w.state().board().geometry().neighbors_raw(plot(7)) {
                if p != plot(6) {
                    w.set_terrain(p, Terrain::Mountain, false);
                    // All alternative approaches must be known impassable.
                    // An unexplored mountain is still a prospective route.
                    w.remember_plot(
                        A,
                        p,
                        c6_sim::visibility::snapshot_plot_for_player(
                            stock_rules().0,
                            w.state(),
                            A,
                            p,
                        ),
                    );
                }
            }
            unit
        });
        let v = view(&sim);
        assert!(v.is_visible(plot(7)));
        let mut q = v.spatial_queries();
        assert!(
            q.ordered(unit, plot(7), MovePolicy::PREVIEW, None)
                .is_none(),
            "{blocker:?}"
        );
        assert!(
            q.attack_origins(unit, AttackMode::Melee, plot(7), 1)
                .is_empty()
        );
    }
}

#[test]
fn city_projects_across_a_river_but_a_ranged_order_cannot_use_melee() {
    let i = stock_rules().1;
    for kind in [i.warrior, i.archer] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 1);
            found(w, B, 7);
            w.set_war(A, B, true);
            w.set_river(plot(6), c6_core::Direction::East);
            spawn(w, A, kind, 5)
        });
        let v = view(&sim);
        let mut q = v.spatial_queries();
        assert!(
            q.reach(unit, 1)
                .iter()
                .find(|a| a.plot == plot(6))
                .unwrap()
                .remaining
                .is_zero()
        );
        if kind == i.archer {
            assert!(
                q.ordered(unit, plot(7), MovePolicy::PREVIEW, None)
                    .is_none(),
                "{kind:?}"
            );
            assert!(
                q.attack_origins(unit, AttackMode::Melee, plot(7), 1)
                    .is_empty()
            );
        } else {
            assert_eq!(
                q.ordered(unit, plot(7), MovePolicy::PREVIEW, None).unwrap()[0].remaining,
                MovementPoints::ONE
            );
            let mut copy = restore(&sim);
            let order = Command::Movement(AttackMove {
                unit,
                destination: plot(7),
            });
            let report = sim.execute(A, order.clone()).unwrap();
            assert!(
                report
                    .events
                    .iter()
                    .any(|e| matches!(e, GameEvent::CombatResolved { .. }))
            );
            assert_eq!(report, copy.execute(A, order).unwrap());
            assert_eq!(sim.state(), copy.state());
        }
    }
}

#[test]
fn peaceful_theological_destination_checks_the_carried_faith() {
    let i = stock_rules().1;
    for same in [true, false] {
        let (mut sim, (unit, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 1);
            let away = found(w, B, 20);
            let a = crate::layers::religion(w, A, home);
            let b = crate::layers::religion(w, B, away);
            let unit = spawn(w, A, i.apostle, 5);
            let enemy = spawn(w, B, i.apostle, 7);
            w.edit_unit(unit, |u| u.religion = Some(a));
            w.edit_unit(enemy, |u| u.religion = Some(if same { a } else { b }));
            (unit, enemy)
        });
        let v = view(&sim);
        let mut q = v.spatial_queries();
        assert_eq!(
            q.attack_origins(unit, AttackMode::Theological, plot(7), 1)
                .contains(&plot(6)),
            !same
        );
        assert_eq!(
            q.ordered(unit, plot(7), MovePolicy::PREVIEW, None)
                .is_some(),
            !same
        );
        issue(
            &mut sim,
            AttackMove {
                unit,
                destination: plot(7),
            },
        );
        assert_eq!(sim.state().units().get(enemy).unwrap().hp == 100, same);
    }
}

#[test]
fn stacked_emergency_refill_matches_individual_formation_and_shared_reach() {
    let (r, i) = stock_rules();
    for escort in [false, true] {
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            let away = found(w, B, 20);
            found(w, A, 1);
            w.set_war(A, B, true);
            w.claim_plot_for_city(away, plot(5));
            let unit = spawn(w, A, i.warrior, 5);
            if escort {
                let other = spawn(w, A, i.builder, 5);
                w.link_escort(unit, other);
                w.edit_unit(other, |u| u.movement = MovementPoints::ZERO);
            }
            w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
            spawn(w, A, i.scout, 10);
            spawn(w, B, i.warrior, 9);
            for kind in [EmergencyKind::Military, EmergencyKind::Nuclear] {
                w.edit_congress(|g| {
                    g.emergencies.push(Emergency {
                        key: EmergencyKey { kind, target: B },
                        stage: Stage::Active,
                        objective: Some(plot(20)),
                        victim: Some(A),
                        progress: 0,
                        forced_failure: false,
                        success: false,
                        start: 0,
                        end: 32,
                        entrants: vec![Entrant {
                            player: A,
                            score: 0,
                        }],
                    })
                });
            }
            unit
        });
        let expected = MovementPoints::from_whole(4);
        assert_eq!(
            c6_sim::movement::max_movement(r, sim.state(), unit),
            expected
        );
        let v = view(&sim);
        let mut q = v.spatial_queries();
        let mut plan = q.prepare_reach(unit, 2).unwrap();
        assert!(plan.bound() >= 4);
        let at = plan.reach().arrival(plot(8)).unwrap();
        assert_eq!((at.turn, at.unit_remaining), (1, Some(MovementPoints::ONE)));
        assert_eq!(plan.take_path_to(plot(8)).unwrap().last(), Some(&at));
        assert!(
            q.attack_positions(unit, AttackMode::Melee, plot(9))
                .iter()
                .any(|p| p.plot == plot(8) && p.next_turn)
        );
        assert_eq!(
            q.ordered(unit, plot(9), MovePolicy::PREVIEW, None)
                .unwrap()
                .last()
                .unwrap()
                .turn,
            1
        );
    }
}

#[test]
fn ranged_pursuit_can_reach_a_defender_without_booking_an_illegal_melee_attack() {
    let i = stock_rules().1;
    let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_war(A, B, true);
        spawn(w, B, i.warrior, 7);
        spawn(w, A, i.archer, 5)
    });
    let v = view(&sim);
    let mut q = v.spatial_queries();
    assert!(q.can_reach_defender(unit, plot(7), 2));
    assert!(
        q.ordered(unit, plot(7), MovePolicy::PREVIEW, None)
            .is_none()
    );
    assert!(
        q.attack_origins(unit, AttackMode::Melee, plot(7), 1)
            .is_empty()
    );
    assert!(
        q.attack_origins(unit, AttackMode::Ranged, plot(7), 1)
            .contains(&plot(5))
    );
}
