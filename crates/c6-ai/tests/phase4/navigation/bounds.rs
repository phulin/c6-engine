use super::*;
use c6_core::UnitKind;

pub(super) fn compare(sim: &Simulator, id: UnitId) {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    let start = sim.state().units().get(id).unwrap().plot;
    let mut q = view.spatial_queries(Default::default());
    for turns in [1, 2] {
        let bound = q.step_bound(id, turns);
        let stops = q.reach(id, turns).to_vec();
        let mut independent = view.spatial_queries(Default::default());
        let mut plan = independent.prepare_reach(id, turns).unwrap();
        assert_eq!(plan.bound(), bound);
        for (index, at) in stops.iter().enumerate() {
            assert_eq!(plan.reach().arrival(at.plot), Some(*at));
            assert_eq!(plan.reach().arrival_index(at.plot), Some(index));
        }
        if let Some(at) = stops.last() {
            let wanted = q.take_path_to(id, at.plot).unwrap().to_vec();
            assert_eq!(plan.take_path_to(at.plot), Some(wanted.as_slice()));
            assert!(plan.take_path_to(at.plot).is_none());
            assert_eq!(plan.reach().arrival(at.plot), Some(*at));
            q.reach(id, turns);
        }
        for (i, at) in stops.iter().enumerate() {
            assert_eq!(q.arrival_index(at.plot), Some(i));
            assert_eq!(q.arrival(at.plot), Some(*at));
            assert!(
                view.distance(start, at.plot) <= bound,
                "{start:?} -> {at:?}, {turns} turns, bound {bound}"
            );
        }
        for at in stops {
            q.reach(id, turns);
            let begins = q.can_begin_path(at.plot);
            let path = q.take_path_to(id, at.plot).unwrap();
            assert_eq!(begins, path.iter().any(|a| a.turn == 0 && a.can_stop));
            assert!(q.arrival(at.plot).is_none());
        }
    }
}

#[test]
fn indexed_stops_and_bounds_cover_remembered_routes_embark_and_landings() {
    let r = stock_rules();
    for tier in [
        RouteTier::None,
        RouteTier::Industrial,
        RouteTier::Modern,
        RouteTier::Railroad,
    ] {
        for mp in [0, 63, 64, 255, 257, 512] {
            let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
                corridor(w);
                let id = spawn(w, A, UnitKind::Warrior, 2);
                w.edit_unit(id, |u| {
                    u.movement = Mp::from_q8(mp);
                    u.has_moved = mp != 512;
                });
                for x in 1..=20 {
                    w.set_route(plot(x), tier);
                    let seen =
                        c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, plot(x));
                    w.remember_plot(A, plot(x), seen);
                    if x > 4 {
                        w.set_route(plot(x), RouteTier::None);
                    }
                }
                id
            });
            compare(&sim, id);
        }
    }
    for escort in [false, true] {
        let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            corridor(w);
            w.player_facts_mut(A)
                .unwrap()
                .techs
                .insert(c6_core::TechKind::Shipbuilding.index());
            for x in 1..=4 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            let id = spawn(w, A, UnitKind::Warrior, 3);
            w.edit_unit(id, |u| u.embarked = true);
            if escort {
                let ship = spawn(w, A, UnitKind::Galley, 3);
                w.link_escort(ship, id);
            }
            for x in 1..=10 {
                let seen = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, plot(x));
                w.remember_plot(A, plot(x), seen);
            }
            id
        });
        compare(&sim, id);
    }
}

#[test]
fn only_current_reach_exposes_labels_and_wait_does_not_begin_a_path() {
    let (sim, (id, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        let id = spawn(w, A, UnitKind::Warrior, 3);
        w.edit_unit(id, |u| {
            u.movement = Mp::from_q8(64);
            u.has_moved = true;
        });
        (id, spawn(w, B, UnitKind::Warrior, 12))
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert_eq!(q.step_bound(id, 1), 0);
    assert_eq!(q.step_bound(id, 2), 2);
    assert_eq!(q.step_bound(other, 2), 0);
    for n in 0..8 {
        q.reach(id, 2);
        assert_eq!(q.arrival(plot(4)).unwrap().turn, 1);
        assert!(!q.can_begin_path(plot(4)));
        assert!(q.arrival(PlotId::NONE).is_none());
        assert!(q.arrival(plot(3)).is_none());
        match n {
            0 => {
                q.reach(id, 1);
            }
            1 => {
                q.reach(other, 2);
            }
            2 => {
                q.route(id, plot(4));
            }
            3 => {
                q.frontier(id);
            }
            4 => {
                q.attack_positions(id, AttackMode::Melee, plot(4));
            }
            5 => {
                q.danger();
            }
            6 => {
                assert!(
                    q.ordered(
                        other,
                        plot(4),
                        c6_sim::movement::search::MovementPolicy::MOVE
                    )
                    .is_none()
                );
                assert!(q.take_path_to(id, plot(4)).is_none());
            }
            _ => {
                q = v.spatial_queries(q.into_scratch(None));
            }
        }
        assert!(q.arrival_index(plot(4)).is_none());
        assert!(q.arrival(plot(4)).is_none());
    }
}

#[test]
fn full_fractional_pool_still_allows_one_ordinary_step() {
    let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        let id = spawn(w, A, UnitKind::Warrior, 3);
        w.edit_unit(id, |u| {
            u.movement = Mp::QUARTER;
            u.movement_start = u.movement;
        });
        id
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert_eq!(q.step_bound(id, 1), 1);
    assert!(q.reach(id, 1).iter().any(|a| a.plot == plot(4)));
    compare(&sim, id);
}
