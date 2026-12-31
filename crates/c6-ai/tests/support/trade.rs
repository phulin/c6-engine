use super::*;
use c6_sim::state::{ProductionItem, ProductionOrder};

pub(crate) fn setup(w: &mut WorldMut<'_>, end: u32) -> (CityId, CityId, UnitId) {
    let rules = stock_rules();
    let start = found(w, A, 2);
    let dest = found(w, B, end);
    w.set_met(A, B);
    for (owner, city) in [(A, start), (B, dest)] {
        for i in 0..w.board().plot_count() {
            w.set_plot_discovered(owner, c6_core::PlotId::new((i) as u32), true);
        }
        w.append_city_order(
            city,
            ProductionOrder {
                item: ProductionItem::Unit(UnitKind::Warrior),
                cost: 100_000,
                progress: 0,
                fraction: 0,
            },
        );
        w.set_trade_capacity(owner, 2);
        w.set_current_tech(owner, Some(TechKind::Rocketry));
        w.set_current_civic(owner, Some(rules.civics.last().unwrap().kind));
    }
    (start, dest, spawn(w, A, UnitKind::Trader, 2))
}

pub(crate) fn send(sim: &mut Simulator, trader: UnitId, destination: CityId) {
    sim.execute(
        A,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        }),
    )
    .unwrap();
}

pub(crate) fn allowed(sim: &Simulator, trader: UnitId, destination: CityId) -> bool {
    let v = PlayerView::from_simulator(sim, A).unwrap();
    let shown = v.legal_trade_destinations(trader).contains(&destination);
    assert_eq!(shown, v.trade_search().can_establish(trader, destination));
    shown
}
