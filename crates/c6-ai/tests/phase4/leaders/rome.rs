use super::*;
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_core::{Direction, RouteTier};
use c6_rules::Feature;
use c6_sim::state::ProductionItem;

fn setup(w: &mut WorldMut<'_>) {
    let r = stock_rules();
    let leader = r.leader(Some(Leader::Trajan)).unwrap();
    {
        w.set_leader(A, Some(Leader::Trajan));
    };
    {
        w.grant_unique_unit_index(A, leader.unit(UnitKind::Swordsman).index());
        w.set_unique_district_index(A, leader.district(DistrictKind::Aqueduct).index(), true);
    };
    w.set_leader(B, Some(Leader::QinShiHuang));
    for i in 0..w.board().plot_count() {
        w.set_plot_discovered(A, c6_core::PlotId::new((i) as u32), true);
    }
}

#[test]
fn duel_opening_grants_monument_palace_and_post_before_first_production() {
    let mut sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let settler = sim.state().players().get(A).unwrap().units[0];
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();
    let s = sim.state();
    assert_eq!(
        s.players().get(B).unwrap().leader,
        Some(Leader::QinShiHuang)
    );
    assert_eq!(
        s.players()
            .iter()
            .filter(|(_, p)| p.kind == PlayerKind::CityState)
            .count(),
        2
    );
    assert!(
        s.players()
            .iter()
            .any(|(_, p)| p.kind == PlayerKind::Barbarian)
    );
    let id = s.players().get(A).unwrap().capital;
    let city = s.cities().get(id).unwrap();
    assert!(city.has_operating_building(BuildingKind::Palace));
    assert!(city.has_operating_building(BuildingKind::Monument));
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.observed_trading_post(id));
    assert!(
        !view
            .iter_producible_items(id)
            .collect::<Vec<_>>()
            .contains(&ProductionItem::Building(BuildingKind::Monument))
    );
    let culture = view.city_yields(id).culture;
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state
        .world_mut(&mut context)
        .pillage_building(id, BuildingKind::Monument);
    let other = Simulator::from_snapshot(state);
    // README seats default to computer Prince. The full-loyalty Monument
    // contributes two Culture before the +8% local handicap modifier.
    assert_eq!(
        culture
            - PlayerView::from_simulator(&other, A)
                .unwrap()
                .city_yields(id)
                .culture,
        216
    );
}

#[test]
fn founding_uses_trade_range_and_refuels_at_intermediate_posts() {
    for (last, via, connect) in [(17, false, true), (18, false, false), (21, true, true)] {
        let (sim, (capital, target)) = scenario(&[PlayerKind::Major; 2], |w| {
            setup(w);
            let capital = found(w, A, 2);
            if via {
                found(w, A, 11);
            }
            (capital, found(w, A, last))
        });
        let s = sim.state();
        let target_city = s.cities().get(target).unwrap();
        assert!(target_city.has_building(BuildingKind::Monument));
        assert!(!target_city.has_building(BuildingKind::Palace));
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(view.observed_trading_post(target));
        assert_eq!(s.board().route(plot(6)) == RouteTier::Ancient, connect);
        if connect {
            for x in 2..=last {
                assert_eq!(s.board().route(plot(x)), RouteTier::Ancient);
            }
            let offer = view.trade_search().bid(capital, target, None).unwrap();
            assert_eq!(
                offer.dispatched_q8.hundredths().gold,
                if via { 200 } else { 100 }
            );
            assert_eq!(
                offer.dispatched_q8.hundredths(),
                economy::trade::route_yields(sim.rules(), s, capital, target)
            );
        }
    }
}

#[test]
fn capture_connects_the_new_post_and_converts_an_aqueduct_to_a_bath() {
    let r = stock_rules();
    let (mut sim, (capital, city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        setup(w);
        let capital = found(w, A, 2);
        let city = found(w, B, 9);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Aqueduct,
                plot: plot(10),
            },
        );
        w.set_city_hp(city, 1);
        w.set_war(A, B, true);
        (capital, city, spawn(w, A, UnitKind::Warrior, 8))
    });
    attack(&mut sim, unit, 9);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    let s = sim.state();
    assert_eq!(s.victory().unwrap().winner, A);
    let bath = r
        .leader(Some(Leader::Trajan))
        .unwrap()
        .district(DistrictKind::Aqueduct);
    assert_eq!(
        s.districts()
            .get(s.board().district(plot(10)).unwrap())
            .unwrap()
            .kind,
        bath
    );
    assert!(
        s.cities()
            .get(city)
            .unwrap()
            .trading_posts
            .contains(A.index())
    );
    assert_eq!(economy::trade::route_yields(r, s, capital, city).gold, 100);
    for x in 2..=9 {
        assert_eq!(s.board().route(plot(x)), RouteTier::Ancient);
    }
}

#[test]
fn bath_adds_housing_and_amenities_separately_from_water_and_geothermal_bonuses() {
    let r = stock_rules();
    let bath = r
        .leader(Some(Leader::Trajan))
        .unwrap()
        .district(DistrictKind::Aqueduct);
    let def = r.district(bath);
    assert_eq!(
        (def.cost, def.maintenance, def.engineer_charge_percent),
        (18, 0, 20)
    );
    let military_engineering = r
        .techs
        .iter()
        .find(|t| t.key == "military_engineering")
        .unwrap()
        .kind;
    for fresh in [false, true] {
        scenario(&[PlayerKind::Major; 2], |w| {
            setup(w);
            if fresh {
                w.set_river(plot(3), Direction::West);
            }
            w.set_terrain(plot(5), Terrain::Mountain, false);
            w.recompute_fresh_water();
            let city = found(w, A, 3);
            let site = |kind| ProductionItem::District {
                kind,
                plot: plot(4),
            };
            assert!(economy::can_produce(r, w.state(), city, site(bath)).is_err());
            w.grant_tech(A, TechKind::Engineering);
            assert!(
                economy::can_produce(r, w.state(), city, site(DistrictKind::Aqueduct)).is_err()
            );
            economy::can_produce(r, w.state(), city, site(bath)).unwrap();
            let housing = |s: &GameState| economy::city_housing(r, s, city);
            let amenities = |s: &GameState| economy::city_net_amenities(r, s, city);
            let h = housing(w.state());
            let n = amenities(w.state());
            economy::complete_item(w, city, site(bath));
            assert!(
                w.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .tech_boosts
                    .contains(military_engineering.index())
            );
            assert_eq!(housing(w.state()), h + if fresh { 4 } else { 6 });
            assert_eq!(amenities(w.state()), n + 1);
            w.set_feature(PlotId::new(4 * 24 + 4), Feature::GeothermalFissure);
            assert_eq!(amenities(w.state()), n + 2);
            let district = w.state().board().district(plot(4)).unwrap();
            w.set_district_pillaged(district, true);
            assert_eq!((housing(w.state()), amenities(w.state())), (h, n));
        });
    }
}

#[test]
fn upgrade_buys_a_fort_charge_with_ten_iron_and_the_next_upgrade_needs_no_more_iron() {
    let r = stock_rules();
    let legion = r
        .leader(Some(Leader::Trajan))
        .unwrap()
        .unit(UnitKind::Swordsman);
    let def = r.unit(legion);
    assert_eq!(
        (def.cost, def.melee, def.base_movement, def.maintenance),
        (110, 40, 2, 2)
    );
    let successor = def.upgrade_to.unwrap();
    assert_eq!(r.unit(successor).key, "man_at_arms");
    let (mut sim, old) = scenario(&[PlayerKind::Major; 2], |w| {
        setup(w);
        found(w, A, 2);
        found(w, B, 17);
        let old = spawn(w, A, UnitKind::Warrior, 3);
        {
            w.set_gold(A, 26000);
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                10,
            );
        };
        assert!(economy::actions::prepare_upgrade(r, w.state(), A, old).is_err());
        {
            w.grant_tech(A, TechKind::IronWorking);
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                9,
            );
        };
        assert!(economy::actions::prepare_upgrade(r, w.state(), A, old).is_err());
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                10,
            )
        };
        old
    });
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit: old }))
        .unwrap();
    let player = sim.state().players().get(A).unwrap();
    assert_eq!(
        (
            player.gold,
            player.strategic_stock[ResourceKind::Iron.index()]
        ),
        (11000, 0)
    );
    let soldier = player.units[0];
    let u = sim.state().units().get(soldier).unwrap();
    assert_eq!((u.kind, u.charges), (legion, 1));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_unit_movement(soldier, w.unit(soldier).movement_start);
    {
        w.grant_tech(A, TechKind::Apprenticeship)
    };
    let mut sim = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let fort = r
        .improvements
        .iter()
        .find(|i| i.key == "roman_fort")
        .unwrap()
        .kind;
    assert_eq!(view.legal_improvements(soldier), [fort]);
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit: soldier }))
        .unwrap();
    let player = sim.state().players().get(A).unwrap();
    let u = sim.state().units().get(player.units[0]).unwrap();
    assert_eq!((u.kind, u.charges, player.gold), (successor, 0, 0));
}
