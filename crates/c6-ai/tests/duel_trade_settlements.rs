//! Stage an existing route and later rail construction on the default Duel.
use c6_core::UnitKind;
use c6_core::{PlayerId, PlotId, RouteTier};
use c6_rules::{CityState, Leader};
use c6_sim::state::congress::{Resolution, Target};
use c6_sim::{Command, Simulator, UnitOrder, economy::trade, lifecycle, visibility};
use c6_view::PlayerView;

#[test]
fn surveyed_trade_route_keeps_its_price_after_a_faster_line_opens() {
    let rome = PlayerId::new(0);
    let minor = PlayerId::new(2);
    let sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let r = sim.rules();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for owner in [rome, minor] {
        let settler = *w
            .state()
            .players()
            .get(owner)
            .unwrap()
            .units
            .iter()
            .find(|&&u| w.state().units().get(u).unwrap().kind == UnitKind::Settler)
            .unwrap();
        let p = lifecycle::can_found_city(r, w.state(), owner, settler).unwrap();
        lifecycle::apply_found_city(&mut w, owner, settler, p, String::new());
    }
    w.set_met(rome, minor);
    let owner = w.state().players().get(rome).unwrap();
    let origin = owner.capital;
    let dest = w.state().players().get(minor).unwrap().capital;
    let center = w.state().cities().get(dest).unwrap().plot;
    let mut unit = *w.state().units().get(owner.units[0]).unwrap();
    unit.kind = UnitKind::Trader;
    unit.plot = w.state().cities().get(origin).unwrap().plot;
    let trader = w.spawn_unit(unit);
    w.edit_player(rome, |player| player.trade_capacity = 1);
    let memory = visibility::snapshot_plot_for_player(r, w.state(), rome, center);
    for i in 0..w.board().plot_count() {
            w.set_plot_discovered(rome, c6_core::PlotId::new((i) as u32), true);
            w.set_plot_visible(rome, c6_core::PlotId::new((i) as u32), true);
        }
        w.set_remembered_plot(rome, center, memory);
    let route = trade::prepare_route(r, w.state(), rome, trader, dest).unwrap();
    for n in 0..w.state().board().plot_count() {
        let p = PlotId::new(n as u32);
        if !route.path.contains(&p) && w.state().board().is_passable_land(p) {
            w.set_route(p, RouteTier::Railroad);
        }
    }
    assert!(
        trade::Search::new(r, w.state(), w.state().cities().get(origin).unwrap().owner)
            .bid(origin, dest, None)
            .unwrap()
            .dispatched_q8
            .hundredths()
            .gold
            > 300
    );
    w.remember_itinerary(origin, dest, route.path.clone());
    let mut sim = Simulator::from_snapshot(s);
    let view = PlayerView::from_simulator(&sim, rome).unwrap();
    let market = view.foreign_market(origin, dest).unwrap();
    let saved = bincode::serialize(&market).unwrap();
    let before = view.trade_search().bid(origin, dest, None).unwrap();
    assert_eq!(before.dispatched_q8.hundredths().gold, 300);
    sim.execute(
        rome,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: dest,
        }),
    )
    .unwrap();
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), origin),
        before.dispatched_q8.hundredths()
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let rail = route.path[1];
    w.set_route(rail, RouteTier::Railroad);
    for damaged in [false, true] {
        w.set_route_pillaged(rail, damaged);
        for x in &route.path {
                w.set_plot_visible(rome, *x, true);
            };
        let sim = Simulator::from_snapshot(w.state().clone());
        let view = PlayerView::from_simulator(&sim, rome).unwrap();
        let current = view.trade_search().bid(origin, dest, None).unwrap();
        assert_eq!(
            current.dispatched_q8.hundredths(),
            trade::city_trade_route_yields(r, sim.state(), origin)
        );
        assert_eq!(current.dispatched_q8.hundredths().gold > 300, !damaged);
    }
    w.set_plot_visible(rome, center, false);
    w.edit_congress(|congress| {
        congress.resolutions.push(Resolution {
            target: Target::CityStates(CityState::Ayutthaya.category()),
            support: true,
        })
    });
    let sim = Simulator::from_snapshot(s);
    let view = PlayerView::from_simulator(&sim, rome).unwrap();
    assert!(view.foreign_market(origin, dest).is_none());
    let remembered = bincode::deserialize(&saved).unwrap();
    let bid = view
        .trade_search()
        .bid(origin, dest, Some(&remembered))
        .unwrap();
    assert_eq!(bid.dispatched_q8.hundredths().culture, 200);
    assert_eq!(
        bid.dispatched_q8.hundredths(),
        trade::city_trade_route_yields(r, sim.state(), origin)
    );
}
