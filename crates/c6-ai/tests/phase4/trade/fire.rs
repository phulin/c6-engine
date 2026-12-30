use super::*;
use c6_core::UnitKind;
use c6_rules::{
    Difficulty,
    Feature::{self, *},
};
use c6_sim::movement::search::MovementPolicy as MovePolicy;

// The only crossing between (2,3) and (6,3) runs through (4,4).
const CROSSING: PlotId = PlotId::new(4 * 24 + 4);
fn corridor(w: &mut WorldMut<'_>, feature: Feature) {
    for raw in 0..192 {
        let p = PlotId::new(raw);
        if p != plot(2) && p != plot(6) && !(99..=102).contains(&raw) {
            w.set_terrain(p, Terrain::Mountain, false);
        }
    }
    w.set_feature(CROSSING, feature);
}

// Record the map before changing the hidden tile and restore its observation
// independently of the live terrain.
fn observe(sim: &Simulator, live: Feature, visible: bool) -> Simulator {
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for raw in 0..192 {
        let p = PlotId::new(raw);
        let memory = c6_sim::visibility::snapshot_plot_for_player(sim.rules(), w.state(), A, p);
        w.remember_plot(A, p, memory);
    }
    w.update_player_sight(A, |s, _, _| {
        for i in 0..192 {
            s.visible.insert(i);
        }
        if !visible {
            s.visible.remove(CROSSING.index());
        }
    });
    w.set_feature(CROSSING, live);
    Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap())
}

#[test]
fn fire_blocks_computer_and_automated_crossings_except_on_either_destination_axis() {
    for (human, automated, blocked) in [
        (false, false, true),
        (true, false, false),
        (true, true, true),
    ] {
        let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            corridor(w, BurningWoods);
            w.set_terrain(PlotId::new(124), Terrain::Grassland, false);
            if human {
                w.edit_player(A, |player| {
                    player.set_human_difficulty(Some(Difficulty::Prince))
                });
            }
            let u = spawn(w, A, UnitKind::Scout, 2);
            if automated {
                w.edit_unit(u, |u| u.standing_order = StandingOrder::AutomateExploration);
            }
            u
        });
        let sim = observe(&sim, BurningWoods, true);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = view.spatial_queries(Default::default());
        assert_eq!(q.route(id, plot(6)).is_none(), blocked);
        // A failed search must not exclude a later goal on the same row or column as the fire.
        for goal in [PlotId::new(101), PlotId::new(124), CROSSING] {
            assert!(
                q.route(id, goal)
                    .unwrap()
                    .iter()
                    .any(|a| a.plot == CROSSING)
            );
        }
        assert_eq!(q.ordered(id, plot(6), MovePolicy::KNOWN).is_none(), blocked);
        assert_eq!(q.reach(id, 2).iter().any(|a| a.plot == CROSSING), !blocked);
        assert_eq!(q.observed_influence()[CROSSING.index()], 80);
        let cooled = observe(&sim, BurntWoods, true);
        let view = PlayerView::from_simulator(&cooled, A).unwrap();
        let mut q = view.spatial_queries(Default::default());
        assert!(q.route(id, plot(6)).is_some());
        assert_eq!(q.observed_influence()[CROSSING.index()], 0);
    }
}

#[test]
fn fire_trade_uses_live_features_for_quotes_and_dispatch() {
    for (last, live, visible, open, influence) in [
        (BurntRainforest, BurningRainforest, false, false, 0),
        (BurningRainforest, BurntRainforest, false, true, 80),
        (BurntRainforest, BurningRainforest, true, false, 80),
        (BurningRainforest, BurntRainforest, true, true, 0),
    ] {
        let (sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let result = setup(w, 6);
            corridor(w, last);
            result
        });
        let sim = observe(&sim, live, visible);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.trade_search()
                .bid(origin, dest, Option::None)
                .is_some(),
            open
        );
        assert_eq!(
            view.spatial_queries(Default::default())
                .observed_influence()[CROSSING.index()],
            influence
        );
        let command = Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: dest,
        });
        assert_eq!(sim.validate(A, &command).is_ok(), open);
    }
}

#[test]
fn fire_out_of_sight_does_not_block_formation_routes_or_refresh_influence() {
    for remembered in [BurningWoods, BurntWoods] {
        let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            corridor(w, remembered);
            spawn(w, A, UnitKind::Scout, 2)
        });
        let query = |live| {
            let sim = observe(&sim, live, false);
            let view = PlayerView::from_simulator(&sim, A).unwrap();
            assert!(!view.is_visible(CROSSING));
            let mut q = view.spatial_queries(Default::default());
            let path = q.route(id, plot(6)).unwrap().to_vec();
            (path, q.observed_influence())
        };
        let result = query(BurningWoods);
        assert_eq!(result, query(BurntWoods));
        assert_eq!(result.1[CROSSING.index()], remembered.danger() as u16);
    }
}

#[test]
fn fire_features_use_one_antiquity_weight_until_regrowth() {
    use c6_rules::archaeology::priority;
    for f in [BurningWoods, BurningRainforest, BurntWoods, BurntRainforest] {
        assert_eq!(priority(Terrain::Grassland, f), 3);
    }
    assert_eq!(priority(Terrain::Grassland, Woods), 4);
    assert_eq!(priority(Terrain::Grassland, Rainforest), 7);
}

#[test]
fn undiscovered_fire_does_not_affect_influence_and_bermuda_uses_its_own_value() {
    let r = stock_rules();
    let triangle = r
        .natural_wonders
        .iter()
        .position(|w| w.site.teleport)
        .unwrap();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_feature(plot(1), BurningRainforest);
        w.set_feature(plot(3), BurningWoods);
        w.set_terrain(plot(5), Terrain::Ocean, false);
        w.set_natural_wonder(plot(5), c6_core::NaturalWonderKind::new(triangle as u16));
        for x in [3, 5] {
            let p = plot(x);
            w.remember_plot(
                A,
                p,
                c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, p),
            );
        }
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!view.is_discovered(plot(1)));
    let influence = view
        .spatial_queries(Default::default())
        .observed_influence();
    assert_eq!(influence[plot(1).index()], 0);
    assert_eq!(influence[plot(3).index()], 80);
    assert_eq!(influence[plot(5).index()], 10);
}

#[test]
fn frontier_hint_on_a_burning_road_has_no_destination_axis_exemption() {
    let r = stock_rules();
    let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        let unit = spawn(w, A, UnitKind::Scout, 2);
        w.set_feature(plot(3), BurningWoods);
        for x in 2..=6 {
            w.set_route(plot(x), RouteTier::Ancient);
        }
        for y in 0..8 {
            for x in 0..=6 {
                let p = PlotId::new(y * 24 + x);
                let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, p);
                w.remember_plot(A, p, m);
            }
        }
        unit
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.is_visible(plot(3)));
    let mut q = view.spatial_queries(Default::default());
    let hint = [3, 4, 5, 6].map(plot);
    let route = q.route_with_hint(unit, Some(plot(6)), &hint).unwrap();
    assert_eq!(route[0].plot, plot(3));
    let route = q.route_with_hint(unit, Option::None, &hint).unwrap();
    assert!(!route.iter().any(|a| a.plot == plot(3)));
}
