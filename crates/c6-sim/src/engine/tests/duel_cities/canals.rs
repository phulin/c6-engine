//! Seed-one Trajan/Qin. Stage the industrial coastline east of Rome.
use super::*;
use crate::state::ProductionItem::{District, RepairDistrict, Unit, Wonder};
use crate::{
    CityOrder, Command, MovementOrder, UnitOrder, disasters, economy::trade,
    movement::SpatialQueries,
};
use c6_core::{EntityId, PlotId, ResourceKind, RouteTier, UnitId};
use c6_rules::{DistrictRole, Feature, Terrain};

fn row(x: u32) -> PlotId {
    PlotId::new(16 * 44 + x)
}

fn checkpoint(s: &GameState) -> Simulator {
    let mut state: GameState = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(s, &state);
    visibility::refresh_all(
        stock_rules().0,
        &mut state.world_mut(&mut crate::SimRuntime::setup()),
    );
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

fn canal(x: u32) -> ProductionItem {
    let kind = stock_rules()
        .0
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Canal)
        .unwrap()
        .kind;
    District { kind, plot: row(x) }
}
fn panama() -> ProductionItem {
    Wonder {
        kind: stock_rules()
            .0
            .wonders
            .iter()
            .find(|w| w.canal)
            .unwrap()
            .kind,
        plot: row(39),
    }
}
fn build(city: CityId, item: ProductionItem) -> Command {
    Command::City(CityOrder::SetProduction { city, item })
}
fn credit(sim: &mut Simulator, city: CityId, amount: i32) -> Option<ProductionItem> {
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let item = economy::credit_production(stock_rules().0, &mut w, city, amount);
    *sim = checkpoint(w.state());
    item
}

fn stage(ordinary: bool) -> (Simulator, CityId, CityId, UnitId) {
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    assert_eq!(s.cities().get(city).unwrap().plot, row(37));
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let g = w.state().board().geometry().clone();
    for p in g.neighborhood(row(39), 4) {
        w.set_feature(p, Feature::None);
        w.set_resource(p, ResourceKind::NONE);
        w.set_terrain(p, Terrain::Grassland, false);
    }
    let settler = spawn_unit(r, &mut w, ROME, i.settler, row(42), None);
    let port = lifecycle::apply_found_city(r, i, &mut w, ROME, settler, row(42), String::new());
    for x in [39, 40] {
        w.claim_plot_for_city(city, row(x));
    }
    w.set_terrain(row(35), Terrain::Coast, false);
    w.set_terrain(row(41), Terrain::Coast, false);
    if ordinary {
        // Leave exactly one maritime entrance to the eastern settlement.
        for x in 39..=42 {
            for n in g
                .neighbors_raw(row(x))
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if !(38..=42).any(|a| row(a) == n) {
                    w.set_terrain(n, Terrain::Mountain, false);
                }
            }
        }
        for x in 39..=41 {
            w.set_terrain(row(x), Terrain::Coast, false);
        }
    }
    let trader = spawn_unit(r, &mut w, ROME, i.trader, row(37), None);
    let mut player = w.player_mut(ROME).unwrap();
    player.set_trade_capacity(1);
    for t in [
        i.steam_power,
        r.trader_embark_tech.unwrap(),
        r.unit(i.caravel).prereq_tech.unwrap(),
    ] {
        player.insert_tech(t);
    }
    (checkpoint(w.state()), city, port, trader)
}

fn check_access(sim: &Simulator, city: CityId, yes: bool) {
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    let (r, i) = stock_rules();
    assert_eq!(economy::can_train_naval(r, s, c), yes);
    assert_eq!(
        sim.validate(ROME, &build(city, Unit(i.caravel))).is_ok(),
        yes
    );
    let q = SpatialQueries::from_simulator(sim, ROME, Default::default());
    assert_eq!(q.observed_naval_terrain(c.plot), yes);
    assert_eq!(
        s.players().get(ROME).unwrap().remembered[c.plot.index()].navigation
            & crate::state::RememberedPlot::NAVIGABLE_CENTER
            != 0,
        yes
    );
}

#[test]
fn queued_panama_claims_the_swapped_tile_only_at_activation_and_finishes_both_districts() {
    let (mut sim, city, port, _) = stage(false);
    check_access(&sim, city, false);
    sim.execute(ROME, build(city, canal(36))).unwrap();
    assert_eq!(credit(&mut sim, city, 1234), None);
    sim.execute(
        ROME,
        Command::City(CityOrder::QueueProduction {
            city,
            item: panama(),
        }),
    )
    .unwrap();
    let swap = Command::City(CityOrder::SwapTileOwner {
        city: port,
        plot: row(40),
    });
    sim.execute(ROME, swap).unwrap();
    assert!(sim.state().board().district(row(40)).is_none());
    sim.execute(
        ROME,
        Command::City(CityOrder::MoveProduction {
            city,
            from: 1,
            to: 0,
        }),
    )
    .unwrap();
    let s = sim.state();
    let site = s.board().wonder_site(row(39)).unwrap();
    assert_eq!(
        site.connections,
        [s.board().district(row(40)), s.board().district(row(38))]
    );
    let zone = s.board().district(row(38)).unwrap();
    assert_eq!(s.cities().get(city).unwrap().zoning, [zone]);
    assert_eq!(s.districts().get(zone).unwrap().suspended_progress, 1234);
    assert!(sim.validate(ROME, &build(port, canal(40))).is_err());
    check_access(&sim, city, false);
    let mut replay = checkpoint(s);
    for b in [&mut sim, &mut replay] {
        assert_eq!(credit(b, city, 92000), Some(panama()));
        check_access(b, city, true);
        let s = b.state();
        for (x, host) in [(38, city), (40, port)] {
            let d = s
                .districts()
                .get(s.board().district(row(x)).unwrap())
                .unwrap();
            assert_eq!((d.city, d.completed, d.suspended_progress), (host, true, 0));
            assert_ne!(s.board().route(row(x)), RouteTier::None);
        }
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.queue[0].item, canal(36));
        assert!(!c.queue[0].has_progress());
    }
    assert_eq!(sim.state(), replay.state());
}

#[test]
fn acquired_extension_is_unlinked_and_cannot_be_recreated_by_completion() {
    let (mut sim, city, port, _) = stage(false);
    sim.execute(
        ROME,
        Command::City(CityOrder::SwapTileOwner {
            city: port,
            plot: row(40),
        }),
    )
    .unwrap();
    sim.execute(ROME, build(city, panama())).unwrap();
    assert_eq!(credit(&mut sim, city, 2123), None);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    lifecycle::ownership::transfer(stock_rules().0, &mut w, port, CHINA, 100);
    let mut sim = checkpoint(w.state());
    let b = sim.state().board();
    assert_eq!(b.owner(row(40)), Some(CHINA));
    assert_eq!(b.wonder_site(row(39)).unwrap().connections[0], None);
    assert_eq!(credit(&mut sim, city, 92000), Some(panama()));
    assert!(sim.state().board().district(row(40)).is_none());
    check_access(&sim, city, true);
}

#[test]
fn suspended_panama_retains_its_investment_but_front_placement_rechecks_neighbors() {
    let (mut sim, city, _, _) = stage(false);
    sim.execute(ROME, build(city, panama())).unwrap();
    credit(&mut sim, city, 2100);
    sim.execute(
        ROME,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    let sim = checkpoint(sim.state());
    assert!(sim.validate(ROME, &build(city, panama())).is_err());
    let c = sim.state().cities().get(city).unwrap();
    assert!(
        c.suspended
            .iter()
            .any(|o| o.item == panama() && o.progress == 2100)
    );
    assert!(sim.state().board().wonder_site(row(39)).is_some());
    check_access(&sim, city, false);
}

#[test]
fn pillage_closes_the_crossing_but_the_center_keeps_its_domain_and_repair_restores_trade() {
    let (mut sim, city, port, trader) = stage(true);
    let (r, i) = stock_rules();
    let route = |sim: &Simulator, yes| {
        let s = sim.state();
        assert_eq!(trade::observed_path(r, s, city, port, &[]), yes);
        assert_eq!(trade::prepare_route(r, s, ROME, trader, port).is_ok(), yes);
    };
    check_access(&sim, city, false);
    sim.execute(ROME, build(city, canal(38))).unwrap();
    route(&sim, false);
    assert_eq!(credit(&mut sim, city, 99000), Some(canal(38)));
    check_access(&sim, city, true);
    route(&sim, true);
    let id = sim.state().board().district(row(38)).unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let ship = spawn_unit(r, &mut w, ROME, i.caravel, row(39), None);
    disasters::pillage_district(r, &mut w, id);
    let mut sim = checkpoint(w.state());
    let sail = |x| {
        Command::Movement(MovementOrder::MoveUnit {
            unit: ship,
            to: row(x),
        })
    };
    assert!(sim.validate(ROME, &sail(38)).is_err());
    check_access(&sim, city, true);
    route(&sim, false);
    sim.execute(ROME, build(city, RepairDistrict(id))).unwrap();
    assert_eq!(credit(&mut sim, city, 99000), Some(RepairDistrict(id)));
    route(&sim, true);
    let mut replay = checkpoint(sim.state());
    for b in [&mut sim, &mut replay] {
        b.execute(ROME, sail(38)).unwrap();
        b.execute(ROME, sail(37)).unwrap();
        b.execute(
            ROME,
            Command::Unit(UnitOrder::EstablishTradeRoute {
                trader,
                destination: port,
            }),
        )
        .unwrap();
        let path: Vec<_> = (37..=42).map(row).collect();
        assert_eq!(b.state().trade_itinerary(city, port), Some(path.as_slice()));
    }
    assert_eq!(sim.state(), replay.state());
}

#[test]
fn removal_keeps_the_grant_until_the_city_itself_is_replaced() {
    let (mut sim, city, _, _) = stage(true);
    sim.execute(ROME, build(city, canal(38))).unwrap();
    credit(&mut sim, city, 99000);
    let id = sim.state().board().district(row(38)).unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.remove_district(id);
    let mut sim = checkpoint(w.state());
    check_access(&sim, city, true);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.remove_city(city);
    assert!(!w.state().board().center_sea_access(row(37)));
}

#[test]
fn panama_chooses_the_first_complete_axis_again_at_activation() {
    use c6_core::Direction::{NorthEast, SouthWest};
    let (mut sim, city, _, _) = stage(false);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let g = w.state().board().geometry().clone();
    let diagonal = [NorthEast, SouthWest].map(|dir| {
        let p = g.neighbor(row(39), dir).unwrap();
        if w.state().board().city_owner(p).is_none() {
            w.claim_plot_for_city(city, p);
        }
        let outlet = g.neighbor(p, dir).unwrap();
        w.set_terrain(outlet, Terrain::Coast, false);
        p
    });
    let mut sim = checkpoint(w.state());
    sim.execute(ROME, build(city, Unit(stock_rules().1.scout)))
        .unwrap();
    sim.execute(
        ROME,
        Command::City(CityOrder::QueueProduction {
            city,
            item: panama(),
        }),
    )
    .unwrap();
    let mut second = checkpoint(sim.state());
    second
        .state
        .world_with_rules(&second.rules, &mut second.runtime)
        .set_terrain(diagonal[0], Terrain::Grassland, true);
    second = checkpoint(second.state());
    for (branch, expected) in [(&mut sim, diagonal), (&mut second, [row(40), row(38)])] {
        let s = branch.state();
        let Wonder { kind, .. } = panama() else {
            unreachable!()
        };
        assert!(
            economy::wonder_plots(
                stock_rules().0,
                s,
                s.cities().get(city).unwrap(),
                s.players().get(ROME).unwrap(),
                kind
            )
            .any(|p| p == row(39))
        );
        branch
            .execute(
                ROME,
                Command::City(CityOrder::CancelProduction { city, index: 0 }),
            )
            .unwrap();
        let b = branch.state().board();
        assert_eq!(
            b.wonder_site(row(39)).unwrap().connections,
            expected.map(|n| Some(b.district(n).unwrap()))
        );
    }
}

#[test]
fn engineer_completion_publishes_the_city_and_crossing_before_the_next_order() {
    let (mut sim, city, _, _) = stage(true);
    let (r, i) = stock_rules();
    sim.execute(ROME, build(city, canal(38))).unwrap();
    let cost = sim.state().cities().get(city).unwrap().queue[0].cost;
    credit(&mut sim, city, cost - 100);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let unit = spawn_unit(r, &mut w, ROME, i.military_engineer, row(38), None);
    let ship = spawn_unit(r, &mut w, ROME, i.caravel, row(39), None);
    let mut sim = checkpoint(w.state());
    let mut q = SpatialQueries::from_simulator(&sim, ROME, Default::default());
    assert!(q.route(ship, row(37)).is_none());
    let scratch = q.into_scratch(None);
    sim.execute(ROME, Command::Unit(UnitOrder::DistrictProduction { unit }))
        .unwrap();
    check_access(&sim, city, true);
    let mut q = SpatialQueries::from_simulator(&sim, ROME, scratch);
    assert!(q.route(ship, row(37)).is_some());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    let mut replay = checkpoint(sim.state());
    for b in [&mut sim, &mut replay] {
        b.execute(ROME, build(city, Unit(i.caravel))).unwrap();
    }
    assert_eq!(sim.state(), replay.state());
}

#[test]
fn cross_city_extension_uses_the_builders_first_price_and_transfer_reapplies_sea_access() {
    let (mut sim, city, port, _) = stage(false);
    let (r, i) = stock_rules();
    sim.execute(ROME, build(city, canal(36))).unwrap();
    let initial = sim.state().cities().get(city).unwrap().queue[0].cost;
    credit(&mut sim, city, initial);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.player_mut(ROME).unwrap().insert_tech(i.pottery);
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::City(CityOrder::SwapTileOwner {
            city: port,
            plot: row(40),
        }),
    )
    .unwrap();
    sim.execute(ROME, build(city, panama())).unwrap();
    let s = sim.state();
    let far = s.board().district(row(40)).unwrap();
    assert_eq!(
        s.districts().get(far).unwrap().construction_cost * 100,
        initial
    );
    assert_eq!(credit(&mut sim, city, 92000), Some(panama()));
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    lifecycle::ownership::transfer(r, &mut w, city, CHINA, 100);
    let sim = checkpoint(w.state());
    let s = sim.state();
    assert_eq!(s.cities().get(city).unwrap().owner, CHINA);
    assert!(s.board().center_sea_access(row(37)));
    assert_eq!(s.districts().get(far).unwrap().city, port);
    assert!(s.districts().get(far).unwrap().completed);
}
