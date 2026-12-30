use super::*;
use MovementOrder::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn duel<T>(setup: impl FnOnce(&mut WorldMut<'_>, [PlotId; 3]) -> T) -> (Simulator, T) {
    super::duel_on(setup, |b, [a, m, c]| {
        !b.crosses_river(a, m) && !b.crosses_river(m, c)
    })
}

fn issue(sim: &mut Simulator, cmd: Command) {
    let mut cold = restore(sim.state());
    assert_eq!(
        sim.execute(A, cmd.clone()).unwrap(),
        cold.execute(A, cmd).unwrap()
    );
    assert_eq!(sim.state(), cold.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn newly_detected_guard_interrupts_movement_but_leaves_an_attack() {
    for sea in [false, true] {
        let (mut sim, (unit, guard, [from, mid, to])) = duel(|w, row| {
            if sea {
                for p in row {
                    w.set_terrain(p, Terrain::Coast, false);
                }
            }
            let unit = spawn_at(w, A, kind(if sea { "galley" } else { "warrior" }), row[0]);
            let guard = spawn_at(w, B, kind(if sea { "privateer" } else { "scout" }), row[2]);
            if !sea {
                veteran(w, guard, &["ranger", "guerrilla", "ambush", "camouflage"]);
            }
            (unit, guard, row)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries();
        assert!(v.is_visible(to));
        assert!(v.visible_field_target(to).is_none());
        assert!(q.route(unit, to).is_some());
        assert_eq!(q.next_turn_danger()[mid.index()], 0);
        assert!(q.attack_origins(unit, AttackMode::Melee, to, 1).is_empty());
        assert!(
            q.reach(unit, 1)
                .iter()
                .any(|a| a.plot == mid && !a.remaining.is_zero())
        );
        let scratch = q.into_scratch(None);
        issue(
            &mut sim,
            Command::Movement(MoveVia {
                unit,
                via: vec![mid],
                destination: to,
            }),
        );
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let u = v.own_unit(unit).unwrap();
        assert_eq!(u.plot, mid);
        assert_eq!(u.standing_order, StandingOrder::None);
        assert!(u.moved_into_zoc && !u.movement.is_zero());
        assert!(!v.can_step(unit, from));
        assert_eq!(
            v.visible_field_target(to),
            Some(combat::CombatTarget::Unit(guard))
        );
        assert!(v.can_attack(unit, AttackMode::Melee, to));
        let mut q = v.spatial_queries_with_scratch(scratch);
        assert!(q.in_enemy_zone_of_control(unit));
        assert!(q.next_turn_danger()[mid.index()] > 0);
        assert!(q.reach(unit, 1).is_empty());
        assert!(
            q.attack_origins(unit, AttackMode::Melee, to, 1)
                .contains(&mid)
        );
        issue(
            &mut sim,
            Command::Combat(CombatOrder::Attack {
                attacker: unit,
                mode: AttackMode::Melee,
                plot: to,
            }),
        );
    }
}

#[test]
fn observed_control_stops_travel_and_allows_a_same_turn_attack_move() {
    let (mut sim, (unit, enemy, [_, mid, to])) = duel(|w, row| {
        let unit = spawn_at(w, A, kind("warrior"), row[0]);
        let enemy = spawn_at(w, B, kind("warrior"), row[2]);
        (unit, enemy, row)
    });
    let mut q = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .spatial_queries();
    let a = q.reach(unit, 1).iter().find(|a| a.plot == mid).unwrap();
    assert!(a.remaining.is_zero());
    assert_eq!(a.unit_remaining, Some(MovementPoints::ONE));
    assert!(
        q.attack_origins(unit, AttackMode::Melee, to, 1)
            .contains(&mid)
    );
    assert_eq!(
        q.ordered(unit, to, MovePolicy::PREVIEW, None)
            .unwrap()
            .last()
            .unwrap()
            .turn,
        0
    );
    issue(
        &mut sim,
        Command::Movement(AttackMove {
            unit,
            destination: to,
        }),
    );
    assert!(sim.state().units().get(enemy).unwrap().hp < 100);
}

#[test]
fn killing_the_last_controller_releases_the_formation_even_after_restore() {
    for second in [false, true] {
        let (mut sim, (unit, [from, mid, to])) = duel(|w, row| {
            let unit = spawn_at(w, A, kind("warrior"), row[0]);
            let target = spawn_at(w, B, kind("warrior"), row[2]);
            w.edit_unit(target, |u| u.hp = 1);
            if second {
                let n = w
                    .state()
                    .board()
                    .geometry()
                    .neighbors_raw(row[1])
                    .into_iter()
                    .find(|&n| {
                        n.is_some()
                            && !row.contains(&n)
                            && !w.state().board().crosses_river(row[1], n)
                    })
                    .unwrap();
                w.set_terrain(n, Terrain::Grassland, false);
                spawn_at(w, B, kind("warrior"), n);
            }
            (unit, row)
        });
        issue(&mut sim, Command::Movement(MoveUnit { unit, to: mid }));
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let archer = spawn_at(&mut w, A, kind("archer"), from);
        visibility::refresh_all(stock_rules().0, &mut w);
        let mut sim = restore(&state);
        assert!(sim.state().units().get(unit).unwrap().moved_into_zoc);
        issue(&mut sim, fire(archer, to));
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!(u.moved_into_zoc, second);
        assert_eq!(u.movement, MovementPoints::ONE);
        if !second {
            assert!(
                !PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .legal_step_moves(unit)
                    .is_empty()
            );
        }
    }
}

#[test]
fn naval_controller_clears_on_activation_without_leaving_sight() {
    let (mut sim, (ship, [from, mid, _])) = duel(|w, row| {
        for p in row {
            w.set_terrain(p, Terrain::Coast, false);
        }
        let ship = spawn_at(w, A, kind("galley"), row[0]);
        spawn_at(w, B, kind("privateer"), row[2]);
        (ship, row)
    });
    issue(
        &mut sim,
        Command::Movement(MoveUnit {
            unit: ship,
            to: mid,
        }),
    );
    assert!(sim.state().units().get(ship).unwrap().moved_into_zoc);
    loop {
        let player = sim.state().active_player();
        sim.execute(player, Command::EndTurn).unwrap();
        if sim.state().active_player() == A {
            break;
        }
    }
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!v.own_unit(ship).unwrap().moved_into_zoc);
    assert!(v.spatial_queries().in_enemy_zone_of_control(ship));
    assert!(v.can_step(ship, from));
}

#[test]
fn embarked_scout_detects_only_land_and_loses_its_detector_on_upgrade() {
    for water in [true, false] {
        let (sim, (scout, guard, [_, _, to])) = duel(|w, row| {
            w.set_terrain(row[0], Terrain::Coast, false);
            let scout = spawn_at(w, A, kind("scout"), row[0]);
            w.edit_unit(scout, |u| u.embarked = true);
            if water {
                w.set_terrain(row[2], Terrain::Coast, false);
            }
            let guard = spawn_at(
                w,
                B,
                kind(if water { "privateer" } else { "scout" }),
                row[2],
            );
            if !water {
                veteran(w, guard, &["ranger", "guerrilla", "ambush", "camouflage"]);
            }
            (scout, guard, row)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.is_visible(to));
        assert_eq!(
            v.visible_field_target(to),
            (!water).then_some(combat::CombatTarget::Unit(guard))
        );
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        economy::actions::apply_upgrade(
            stock_rules().0,
            &mut w,
            A,
            economy::actions::UpgradePlan {
                unit: scout,
                next_kind: kind("skirmisher"),
                gold_cost_hundredths: 0,
                resource: None,
            },
        );
        visibility::refresh_all(stock_rules().0, &mut w);
        let sim = restore(&state);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.is_visible(to));
        assert!(v.visible_field_target(to).is_none());
    }
}

#[test]
fn a_hidden_escort_cannot_supply_an_observed_blocker_attack_or_speed_limit() {
    use c6_sim::movement::{NavView, evaluate_step, route};
    let measure = |escort: bool| {
        let (sim, (ship, enemy, hidden, [from, mid, to])) = duel(|w, row| {
            for p in row {
                w.set_terrain(p, Terrain::Coast, false);
            }
            let ship = spawn_at(w, A, kind("galley"), row[0]);
            let enemy = spawn_at(w, B, kind("caravel"), row[2]);
            let hidden = escort.then(|| {
                let id = spawn_at(w, B, kind("scout"), row[2]);
                veteran(w, id, &["ranger", "guerrilla", "ambush", "camouflage"]);
                w.edit_unit(id, |u| {
                    u.embarked = true;
                    u.movement = MovementPoints::ZERO;
                });
                w.link_escort(enemy, id);
                id
            });
            (ship, enemy, hidden, row)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries();
        assert_eq!(
            v.visible_field_target(to),
            Some(combat::CombatTarget::Unit(enemy))
        );
        assert!(v.iter_visible_foreign_units().all(|u| Some(u.id) != hidden));
        let mut rt = SimRuntime::rebuild(sim.state());
        let plan = route(
            sim.rules(),
            sim.state(),
            &mut rt,
            ship,
            mid,
            NavView::Actual,
            32,
        )
        .unwrap()[0];
        assert!(plan.remaining.is_zero());
        assert!(
            evaluate_step(
                sim.rules(),
                sim.state(),
                sim.runtime(),
                ship,
                from,
                mid,
                false,
                false
            )
            .unwrap()
            .triggers_zoc
        );
        (
            v.visible_threat(enemy).unwrap().max_movement,
            q.danger().to_vec(),
            q.next_turn_danger().to_vec(),
            q.observed_influence(),
        )
    };
    assert_eq!(measure(false), measure(true));
}

#[test]
fn a_visible_passenger_does_not_reveal_a_stronger_raider_until_contact() {
    use c6_sim::movement::{NavView, evaluate_step, route};
    let (mut sim, (ship, passenger, hidden, [from, mid, to])) = duel(|w, row| {
        for p in row {
            w.set_terrain(p, Terrain::Coast, false);
        }
        let ship = spawn_at(w, A, kind("galley"), row[0]);
        let passenger = spawn_at(w, B, kind("warrior"), row[2]);
        w.edit_unit(passenger, |u| u.embarked = true);
        let hidden = spawn_at(w, B, kind("privateer"), row[2]);
        w.link_escort(hidden, passenger);
        (ship, passenger, hidden, row)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.visible_target(AttackMode::Ranged, to),
        Some(combat::CombatTarget::Unit(passenger))
    );
    let mut q = v.spatial_queries();
    assert!(!q.route(ship, mid).unwrap()[0].remaining.is_zero());
    let mut rt = SimRuntime::rebuild(sim.state());
    let plan = route(
        sim.rules(),
        sim.state(),
        &mut rt,
        ship,
        mid,
        NavView::Actual,
        32,
    )
    .unwrap()[0];
    assert!(plan.remaining.is_zero());
    assert!(
        evaluate_step(
            sim.rules(),
            sim.state(),
            sim.runtime(),
            ship,
            from,
            mid,
            false,
            false
        )
        .unwrap()
        .triggers_zoc
    );
    issue(
        &mut sim,
        Command::Movement(MoveUnit {
            unit: ship,
            to: mid,
        }),
    );
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.visible_target(AttackMode::Ranged, to),
        Some(combat::CombatTarget::Unit(hidden))
    );
    assert_eq!(
        v.own_unit(ship).unwrap().movement,
        plan.unit_remaining.unwrap()
    );
    assert!(v.own_unit(ship).unwrap().moved_into_zoc);
    assert_eq!(
        v.visible_target(AttackMode::Melee, to),
        Some(combat::CombatTarget::Unit(hidden))
    );
}
