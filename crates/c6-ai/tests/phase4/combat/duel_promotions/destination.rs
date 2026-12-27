use super::*;
use MovementOrder::AttackMove;

fn replay(sim: &mut Simulator, unit: UnitId, destination: PlotId) {
    let mut cold = restore(sim.state());
    let order = Command::Movement(AttackMove { unit, destination });
    let report = sim.execute(A, order.clone()).unwrap();
    assert_eq!(cold.execute(A, order).unwrap(), report);
    assert_eq!(cold.state(), sim.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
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
        let mut q = v.spatial_queries();
        let stop = *q.reach(unit, 1).iter().find(|a| a.plot == mid).unwrap();
        assert!(stop.remaining.is_zero());
        assert_eq!(stop.unit_remaining, Some(MovementPoints::ONE));
        assert!(
            q.attack_origins(unit, AttackMode::Melee, to, 1)
                .contains(&mid)
        );
        let path = q.attack_route(unit, to).unwrap();
        assert_eq!(path[0].plot, mid);
        assert_eq!(path[0].remaining.is_zero(), river);
        assert_eq!(path[1].turn, 0);
        replay(&mut sim, unit, to);
        assert!(sim.state().units().get(target).unwrap().hp < 100);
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
        v.spatial_queries().attack_route(unit, to).unwrap()[0].remaining,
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
