use super::*;

fn fork(reverse: bool, reopen: bool, visible: bool) -> (Simulator, UnitId) {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        for i in 0..192 {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
        for x in [2, 9, 10, 34] {
            w.set_terrain(plot(x), Terrain::Grassland, false);
        }
        let mut branches = [8, 58];
        if reverse {
            branches.reverse();
        }
        for x in [3, branches[0], branches[1]] {
            w.set_improvement(plot(x), ids.mountain_tunnel);
        }
        if reopen {
            w.set_improvement_pillaged(plot(8), true);
            w.set_improvement_pillaged(plot(8), false);
        }
        for i in 0..192 {
            let p = PlotId::new(i);
            let memory = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, p);
            w.remember_plot(A, p, memory);
        }
        if visible {
            spawn(w, A, ids.builder, 9);
            spawn(w, A, ids.builder, 34);
        }
        spawn(w, A, ids.warrior, 2)
    })
}

fn first(sim: &Simulator, unit: UnitId) -> PlotId {
    let v = PlayerView::from_simulator(sim, A).unwrap();
    let mut q = v.spatial_queries();
    assert!(q.can_cross_tunnel(unit, plot(9)));
    assert!(q.can_cross_tunnel(unit, plot(34)));
    let route = q.projected_route(unit, plot(10), None, &[]).unwrap();
    assert_eq!(route.len(), 2);
    assert!(route[0].tunnel);
    route[0].plot
}

#[test]
fn equal_cost_links_use_activation_order_including_repair_and_snapshot_restore() {
    for (reverse, reopen, exit) in [(false, false, 34), (true, false, 9), (false, true, 9)] {
        let (sim, u) = fork(reverse, reopen, true);
        assert_eq!(first(&sim, u), plot(exit));
        let data = serde_json::to_vec(&sim.snapshot()).unwrap();
        let restored = Simulator::from_snapshot(serde_json::from_slice(&data).unwrap());
        assert_eq!(first(&restored, u), plot(exit));
    }
}

#[test]
fn remembered_exits_do_not_leak_hidden_activation_order() {
    let (sim, u) = fork(false, false, false);
    let before = first(&sim, u);
    for (reverse, reopen) in [(true, false), (false, true)] {
        let (sim, u) = fork(reverse, reopen, false);
        assert_eq!(first(&sim, u), before);
    }
}

#[test]
fn exploration_unknown_goal_does_not_relax_an_ordinary_path() {
    let (sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, stock_rules().1.scout, 2)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let mut q = v.spatial_queries();
    assert!(q.route(u, plot(10)).is_none());
    for future in [false, true] {
        let path = q.exploration_route(u, plot(10), true, future).unwrap();
        assert_eq!(path.last().unwrap().plot, plot(10));
        assert!(q.route(u, plot(10)).is_none());
    }
}
