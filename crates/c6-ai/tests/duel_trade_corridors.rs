//! Actual seed-one capital sites, with full reconnaissance before dispatch.
use c6_core::UnitKind;
use c6_core::{CityId, PlayerId, PlotId, RouteTier, UnitId, Yields};
use c6_rules::{Leader, stock_rules};
use c6_sim::WorldMut;
use c6_sim::state::GameState;
use c6_sim::{Command, Simulator, UnitOrder, economy::trade, lifecycle, visibility};
use c6_view::PlayerView;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);
const AYUTTHAYA: PlayerId = PlayerId::new(2);
const ZANZIBAR: PlayerId = PlayerId::new(3);

fn reload(s: &GameState) -> Simulator {
    let bytes = bincode::serialize(s).unwrap();
    let state: GameState = bincode::deserialize(&bytes).unwrap();
    assert_eq!(&state, s);
    Simulator::from_snapshot(state)
}

fn reveal(w: &mut WorldMut<'_>, actor: PlayerId) {
    let memories: Vec<_> = (0..w.state().board().plot_count())
        .map(|i| {
            visibility::snapshot_plot_for_player(
                stock_rules(),
                w.state(),
                actor,
                PlotId::new(i as u32),
            )
        })
        .collect();
    w.update_player_sight(actor, |p, _, _| {
        for (i, memory) in memories.iter().copied().enumerate() {
            p.discovered.insert(i);
            p.visible.insert(i);
            p.remembered[i] = memory;
        }
    });
}

fn pair(a: PlayerId, b: PlayerId) -> (GameState, [(CityId, UnitId, PlotId); 2]) {
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .snapshot();
    let r = stock_rules();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ends = [a, b].map(|actor| {
        let p = w.state().players().get(actor).unwrap();
        let settler = *p
            .units
            .iter()
            .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        let mut trader = *w.state().units().get(settler).unwrap();
        let plot = lifecycle::can_found_city(r, w.state(), actor, settler).unwrap();
        let city = lifecycle::apply_found_city(&mut w, actor, settler, plot, String::new());
        w.player_mut(actor).unwrap().set_trade_capacity(1);
        trader.kind = UnitKind::Trader;
        trader.plot = plot;
        (city, w.spawn_unit(trader), plot)
    });
    w.set_met(a, b);
    reveal(&mut w, a);
    reveal(&mut w, b);
    w.set_active_player(a);
    (s, ends)
}

fn send(sim: &mut Simulator, actor: PlayerId, trader: UnitId, destination: CityId) {
    sim.execute(
        actor,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        }),
    )
    .unwrap();
}

fn faster_rails(w: &mut WorldMut<'_>, old: &[PlotId]) {
    for i in 0..w.state().board().plot_count() {
        let plot = PlotId::new(i as u32);
        if !old.contains(&plot) && w.state().board().is_passable_land(plot) {
            w.set_route(plot, RouteTier::Railroad);
        }
    }
}

#[test]
fn reverse_traffic_prices_the_original_line_both_ways_until_transfer() {
    let r = stock_rules();
    for (a, b) in [
        (ROME, AYUTTHAYA),
        (AYUTTHAYA, ROME),
        (QIN, ZANZIBAR),
        (ZANZIBAR, QIN),
    ] {
        let (s, [(dest, first, center), (home, second, _)]) = pair(a, b);
        let mut sim = reload(&s);
        send(&mut sim, a, first, home);
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let mut path = w.state().trade_itinerary(dest, home).unwrap().to_vec();
        path.reverse();
        faster_rails(&mut w, &path);
        reveal(&mut w, b);
        w.set_active_player(b);
        let mut sim = reload(w.state());
        let v = PlayerView::from_simulator(&sim, b).unwrap();
        let market = v.foreign_market(home, dest).unwrap();
        let offer = v.foreign_offer(&market, &[]).unwrap();
        let prior = offer.corridor.as_ref().unwrap();
        assert!(!prior.matches(sim.state(), b, home, dest, center));
        assert_eq!(
            offer.dispatched,
            trade::route_yields(r, sim.state(), home, dest)
        );
        assert_eq!(offer.dispatched.gold, 300);
        assert!(v.can_send_trader_via(second, dest, a, center, &[], Some(prior)));
        let saved = bincode::serialize(&(market, prior)).unwrap();
        send(&mut sim, b, second, dest);
        let sim = reload(sim.state());
        let s = sim.state();
        assert_eq!(s.trade_itinerary(home, dest), Some(path.as_slice()));
        assert_eq!(s.units().get(second).unwrap().plot, path[1]);
        assert_eq!(s.units().get(first).unwrap().plot, path[path.len() - 2]);
        for city in [home, dest] {
            assert_eq!(
                trade::city_trade_route_yields(r, s, city),
                Yields::whole(0, 0, 3, 0, 0, 0)
            );
            assert_eq!(
                s.cities().get(city).unwrap().foreign_routes_passing_through,
                1
            );
        }
        let (market, prior): (trade::ForeignMarket, trade::ObservedItinerary) =
            bincode::deserialize(&saved).unwrap();
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut context);
        w.update_player_sight(b, |p, _, _| {
            p.visible.remove(center.index());
        });
        let sim = reload(w.state());
        let bid = PlayerView::from_simulator(&sim, b)
            .unwrap()
            .trade_bid(home, dest, Some(&market), &[], Some(&prior))
            .unwrap();
        assert_eq!(bid.dispatched, offer.dispatched);
        let confirmed = bid.corridor.unwrap();
        assert!(confirmed.matches(sim.state(), b, home, dest, center));
        w.remove_unit(first);
        assert_eq!(
            trade::city_trade_route_yields(r, w.state(), dest),
            Yields::ZERO
        );
        assert_eq!(
            trade::city_trade_route_yields(r, w.state(), home),
            offer.dispatched
        );
        w.transfer_city(dest, b);
        let sim = reload(w.state());
        assert!(sim.state().trade_routes().is_empty());
        assert!(sim.state().trade_itinerary(home, dest).is_none());
        assert!(sim.state().trade_itinerary(dest, home).is_none());
        assert!(!confirmed.matches(sim.state(), b, home, dest, center));
    }
}

#[test]
fn hidden_reverse_edge_does_not_change_any_observed_terms() {
    let r = stock_rules();
    let (mut s, [(home, trader, _), (dest, _, _)]) = pair(ROME, AYUTTHAYA);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut path = trade::prepare_route(r, w.state(), ROME, trader, dest)
        .unwrap()
        .path;
    faster_rails(&mut w, &path);
    reveal(&mut w, ROME);
    let hidden = path[path.len() / 2];
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.remove(hidden.index());
    });
    let quote = |s: &GameState| {
        let sim = reload(s);
        let v = PlayerView::from_simulator(&sim, ROME).unwrap();
        let o = v.trade_offer(home, dest, &[]).unwrap();
        (o.forecast_q8, o.dispatched_q8, o.received_q8, o.corridor)
    };
    let fresh = quote(w.state());
    assert!(fresh.1.gold > 3 * 256);
    path.reverse();
    w.remember_itinerary(dest, home, path);
    assert_eq!(quote(w.state()), fresh);
    assert_eq!(trade::route_yields(r, w.state(), home, dest).gold, 300);
    w.set_route(hidden, RouteTier::Railroad);
    assert_eq!(quote(w.state()), fresh);
    reveal(&mut w, ROME);
    let price = quote(w.state()).1;
    assert_eq!(
        price.hundredths(),
        trade::route_yields(r, w.state(), home, dest)
    );
    assert!(price.gold > 3 * 256);
    w.set_route_pillaged(hidden, true);
    assert_eq!(quote(w.state()).1.gold, 3 * 256);
}

#[test]
fn domestic_road_requires_a_forward_edge_even_with_an_idle_trader() {
    let r = stock_rules();
    let (mut s, [(home, trader, _), (dest, _, center)]) = pair(ROME, AYUTTHAYA);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.transfer_city(dest, ROME);
    w.edit_city(dest, |city| {
        city.trading_posts.insert(ROME.index());
    });
    let path = trade::prepare_route(r, w.state(), ROME, trader, dest)
        .unwrap()
        .path;
    for &p in &path {
        w.set_route(p, RouteTier::Ancient);
    }
    w.remember_itinerary(dest, home, path.iter().rev().copied().collect());
    reveal(&mut w, ROME);
    let offer = trade::offer(r, w.state(), home, dest, &[]).unwrap();
    assert!(!offer.connected_by_road);
    assert_eq!(offer.dispatched.gold, 100);
    let mut sim = reload(w.state());
    send(&mut sim, ROME, trader, dest);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_route_pillaged(path[1], true);
    reveal(&mut w, ROME);
    let current = trade::offer(r, w.state(), home, dest, &[]).unwrap();
    assert!(current.connected_by_road);
    assert!(
        current
            .corridor
            .unwrap()
            .matches(w.state(), ROME, home, dest, center)
    );
    assert_eq!(
        trade::city_trade_route_yields(r, w.state(), home),
        offer.dispatched
    );
    w.set_route(path[1], RouteTier::None);
    assert!(
        !trade::offer(r, w.state(), home, dest, &[])
            .unwrap()
            .connected_by_road
    );
}
