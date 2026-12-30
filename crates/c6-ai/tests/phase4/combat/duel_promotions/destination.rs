use super::*;
use MovementOrder::AttackMove;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn replay(sim: &mut Simulator, unit: UnitId, destination: PlotId) {
    let mut cold = restore(sim.state());
    let order = Command::Movement(AttackMove { unit, destination });
    let report = sim.execute(A, order.clone()).unwrap();
    assert_eq!(cold.execute(A, order).unwrap(), report);
    assert_eq!(cold.state(), sim.state());
}

#[test]
fn destination_cancels_overlapping_control_only_when_it_projects_across_the_edge() {
    for river in [false, true] {
        let (mut sim, (unit, target, [_, mid, to])) = duel_on(
            |w, [from, mid, to]| {
                let side = w
                    .state()
                    .board()
                    .geometry()
                    .neighbor(from, Direction::NorthEast)
                    .unwrap();
                w.set_terrain(side, Terrain::Grassland, false);
                w.set_feature(side, Feature::None);
                if river {
                    w.set_river(mid, Direction::East);
                }
                let unit = spawn_at(w, A, kind("warrior"), from);
                spawn_at(w, B, kind("warrior"), side);
                let target = spawn_at(w, B, kind("warrior"), to);
                (unit, target, [from, mid, to])
            },
            |b, [from, mid, to]| {
                b.geometry()
                    .neighbor(from, Direction::NorthEast)
                    .is_some_and(|p| {
                        b.is_passable_land(p)
                            && b.natural_wonder(p).is_none()
                            && !b.crosses_river(p, mid)
                    })
                    && !b.crosses_river(from, mid)
                    && !b.crosses_river(mid, to)
            },
        );
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries(Default::default());
        let stop = *q.reach(unit, 1).iter().find(|a| a.plot == mid).unwrap();
        assert!(stop.remaining.is_zero());
        assert_eq!(stop.unit_remaining, Some(MovementPoints::ONE));
        assert!(
            q.attack_origins(unit, AttackMode::Melee, to, 1)
                .contains(&mid)
        );
        let path = q.ordered(unit, to, MovePolicy::PREVIEW).unwrap();
        assert_eq!(path[0].plot, mid);
        assert_eq!(path[0].remaining.is_zero(), river);
        // The operation dispatches only a turn-one node. A direct
        // attack can still spend the warrior's personal action.
        assert_eq!(path[1].turn, u32::from(river));
        replay(&mut sim, unit, to);
        assert_eq!(sim.state().units().get(target).unwrap().hp == 100, river);
        if river {
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            assert!(v.can_attack(unit, AttackMode::Melee, to));
            assert!(v.can_cancel(unit));
        }
    }
}

#[test]
fn concealed_destination_interrupts_attack_move_before_a_new_order_can_strike() {
    let (mut sim, (unit, target, [_, mid, to])) = duel_on(
        |w, row| {
            let unit = spawn_at(w, A, kind("warrior"), row[0]);
            let target = spawn_at(w, B, kind("scout"), row[2]);
            veteran(w, target, &["ranger", "guerrilla", "ambush", "camouflage"]);
            (unit, target, row)
        },
        |b, [a, m, c]| !b.crosses_river(a, m) && !b.crosses_river(m, c),
    );
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.is_visible(to) && v.visible_field_target(to).is_none());
    assert_eq!(
        v.spatial_queries(Default::default())
            .ordered(unit, to, MovePolicy::PREVIEW)
            .unwrap()[0]
            .remaining,
        MovementPoints::ONE
    );
    replay(&mut sim, unit, to);
    assert_eq!(sim.state().units().get(target).unwrap().hp, 100);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.own_unit(unit).unwrap().plot, mid);
    assert!(v.own_unit(unit).unwrap().moved_into_zoc);
    assert!(v.can_attack(unit, AttackMode::Melee, to));
    replay(&mut sim, unit, to);
    assert!(sim.state().units().get(target).is_none_or(|u| u.hp < 100));
}

#[test]
fn attack_move_needs_an_affordable_formation_node_even_with_personal_actions() {
    for escort_moves in [1, 2] {
        let (mut sim, (unit, escort, victim, [_, mid, to])) = duel_on(
            |w, row| {
                let unit = spawn_at(w, A, kind("horseman"), row[0]);
                let escort = spawn_at(w, A, kind("builder"), row[0]);
                w.link_escort(unit, escort);
                w.edit_unit(escort, |u| {
                    u.movement = MovementPoints::from_whole(escort_moves)
                });
                let target = spawn_at(w, B, kind("warrior"), row[2]);
                (unit, escort, target, row)
            },
            |b, [a, m, c]| !b.crosses_river(a, m) && !b.crosses_river(m, c),
        );
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries(Default::default());
        assert!(
            q.attack_origins(unit, AttackMode::Melee, to, 1)
                .contains(&mid)
        );
        let path = q.ordered(unit, to, MovePolicy::PREVIEW).unwrap();
        assert_eq!(path[0].plot, mid);
        assert_eq!(path[1].turn, u32::from(escort_moves == 1));
        replay(&mut sim, unit, to);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let at = v.own_unit(unit).unwrap();
        assert_eq!(at.plot, mid);
        assert_eq!(at.attacks_remaining, u8::from(escort_moves == 1));
        assert_eq!(
            sim.state().units().get(victim).unwrap().hp == 100,
            escort_moves == 1
        );
        assert!(v.own_unit(escort).unwrap().movement.is_zero());
        if escort_moves == 1 {
            assert!(v.can_cancel(unit));
            assert_eq!(
                v.spatial_queries(Default::default())
                    .ordered(unit, to, MovePolicy::PREVIEW)
                    .unwrap()[0]
                    .turn,
                1
            );
            assert!(v.can_attack(unit, AttackMode::Melee, to));
            assert!(!c6_sim::movement::orders::ready_to_move(
                sim.state(),
                A,
                unit
            ));
            replay(&mut sim, unit, to);
            assert_eq!(sim.state().units().get(victim).unwrap().hp, 100);
            let mut sim = restore(sim.state());
            sim.execute(
                A,
                Command::Combat(CombatOrder::Attack {
                    attacker: unit,
                    mode: AttackMode::Melee,
                    plot: to,
                }),
            )
            .unwrap();
            assert!(sim.state().units().get(victim).unwrap().hp < 100);
            assert!(
                !PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .can_cancel(unit)
            );
        }
    }
}

#[test]
fn a_control_lock_keeps_personal_readiness_and_the_adjacent_node() {
    let (mut sim, (unit, target, [from, mid, to])) = duel_on(
        |w, row| {
            let unit = spawn_at(w, A, kind("warrior"), row[0]);
            let target = spawn_at(w, B, kind("warrior"), row[2]);
            (unit, target, row)
        },
        |b, [a, m, c]| !b.crosses_river(a, m) && !b.crosses_river(m, c),
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: mid }),
    )
    .unwrap();
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.own_unit(unit).unwrap().moved_into_zoc);
    assert!(c6_sim::movement::orders::ready_to_move(
        sim.state(),
        A,
        unit
    ));
    assert!(!v.can_step(unit, from));
    assert_eq!(
        v.spatial_queries(Default::default())
            .ordered(unit, to, MovePolicy::PREVIEW)
            .unwrap()[0]
            .turn,
        0
    );
    replay(&mut sim, unit, to);
    assert!(sim.state().units().get(target).unwrap().hp < 100);
}

#[test]
fn a_visible_target_does_not_authorize_fighting_a_newly_revealed_escort() {
    let (mut sim, (unit, guard, [_, mid, to])) = duel_on(
        |w, row| {
            let unit = spawn_at(w, A, kind("warrior"), row[0]);
            let guard = spawn_at(w, B, kind("scout"), row[2]);
            veteran(w, guard, &["ranger", "guerrilla", "ambush", "camouflage"]);
            let worker = spawn_at(w, B, kind("builder"), row[2]);
            w.link_escort(guard, worker);
            (unit, guard, row)
        },
        |b, [a, m, c]| !b.crosses_river(a, m) && !b.crosses_river(m, c),
    );
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.visible_field_target(to).is_none());
    assert!(v.visible_target(AttackMode::Melee, to).is_some());
    replay(&mut sim, unit, to);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.own_unit(unit).unwrap().plot, mid);
    assert!(!v.can_cancel(unit));
    assert_eq!(
        v.visible_field_target(to),
        Some(combat::CombatTarget::Unit(guard))
    );
    assert_eq!(sim.state().units().get(guard).unwrap().hp, 100);
    replay(&mut sim, unit, to);
    assert!(sim.state().units().get(guard).is_none_or(|u| u.hp < 100));
}
