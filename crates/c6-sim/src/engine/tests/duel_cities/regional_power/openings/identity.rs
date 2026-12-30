//! Owner activation through production, loyalty and dispatch on seed one.
use super::*;
use c6_core::ReligionId;
use c6_core::{BeliefId, BuildingKind, DistrictKind, ResourceKind, UnitKind};

fn visible(s: &GameState) -> GameState {
    let mut known = s.clone();
    let mut context = crate::SimRuntime::setup();
    known
        .world_mut(&mut context)
        .update_player_sight(CHINA, |p, b, _| {
            for i in 0..b.plot_count() {
                p.visible.insert(i);
                p.discovered.insert(i);
            }
        });
    known
}

fn unavailable(s: &GameState) {
    let r = stock_rules();
    assert!(
        power::forecast(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            CHINA,
            None
        )
        .is_none()
    );
}

#[test]
fn routed_conversion_relays_before_production_then_growth_and_governor_change_loyalty() {
    let r = stock_rules();
    // Leave the other settlers in place to isolate domestic spread.
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let settler = *w
        .state()
        .players()
        .get(CHINA)
        .unwrap()
        .units
        .iter()
        .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    let center = w.state().units().get(settler).unwrap().plot;
    let home = lifecycle::apply_found_city(&mut w, CHINA, settler, center, String::new());
    let relay = found(&mut w, center, 5);
    let destination = w.state().cities().get(relay).unwrap().plot;
    let edge = found(&mut w, destination, 5);
    for id in [relay, edge] {
        district(&mut w, id, DistrictKind::HolySite);
        w.add_city_building(id, BuildingKind::Shrine);
        w.add_city_building(id, BuildingKind::Temple);
    }
    let worship = r
        .beliefs
        .iter()
        .find(|b| b.worship_building.is_some())
        .unwrap();
    let faith = w.insert_religion(crate::state::Religion {
        id: ReligionId::NONE,
        founder: CHINA,
        holy_city: home,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::ChoralMusic,
        worship: Some(worship.id),
        enhancer: None,
    });
    let trader = spawn_unit(&mut w, CHINA, UnitKind::Trader, center, None);
    w.add_trade_route(crate::state::TradeRoute {
        origin: home,
        destination: relay,
        path: vec![center, destination],
        started_turn: w.state().turn(),
        owner: CHINA,
        turns_remaining: 20,
        trader_unit: trader,
    });
    // Four from the holy city plus one outbound. The newly converted
    // Holy Site then adds two to the last city's four on the same pass.
    w.edit_city(relay, |c| c.add_religion_pressure(faith, 45));
    w.edit_city(edge, |c| {
        c.add_religion_pressure(faith, 44);
        c.set_loyalty_q8(49 * 256);
        c.food_stored = 1499;
    });
    promote(&mut w, edge, Promotion::Provision);
    w.edit_governors(CHINA, |g, _| g.sites[0].2 -= 1);
    w.player_mut(CHINA).unwrap().set_faith(1000000);
    let item = Building(worship.worship_building.unwrap());
    assert!(economy::can_produce(r, w.state(), edge, item).is_err());
    let rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(&mut w);
    unavailable(&s);
    let known = visible(&s);
    let prediction = predict(&known, None);
    assert!(economy::religious_purchase(r, &s, CHINA, edge, UnitKind::Apostle).is_none());
    assert!(
        power::forecast_order(
            crate::World::from_parts(r, &s, &rt),
            CHINA,
            edge,
            Unit(UnitKind::Apostle)
        )
        .is_none()
    );
    let apostle = power::forecast_order(
        crate::World::from_parts(r, &known, &rt),
        CHINA,
        edge,
        Unit(UnitKind::Apostle),
    )
    .unwrap()
    .religious_purchase
    .unwrap();
    assert_eq!(
        (apostle.religion, apostle.charges, apostle.promotions),
        (faith, 3, 1)
    );
    assert!(apostle.affordable);
    let quote =
        power::forecast_order(crate::World::from_parts(r, &known, &rt), CHINA, edge, item).unwrap();
    assert!(quote.producible && quote.affordable_faith);
    for a in &prediction.activation[1..] {
        assert_eq!(a.religion_before_production, Some(faith));
        assert_eq!(a.religion, Some(faith));
    }
    let a = &prediction.activation[2];
    // +20 domestic, +8 governor, +3 founded religion and -3 displeased.
    assert_eq!(a.loyalty_q8, 77 * 256);
    assert_eq!((a.population, a.worked_plots.len()), (2, 2));
    assert!(prediction.cities[2].yields.culture > a.before_production.yields.culture);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.finish_activation(ROME);
    let after = sim.state();
    let c = after.cities().get(edge).unwrap();
    assert_eq!(c.loyalty_q8(), a.loyalty_q8);
    assert_eq!(c.worked_plots, a.worked_plots);
    assert_eq!(c.pressure_q8(faith), 100 * 256);
    assert_eq!(
        economy::religious_purchase(r, after, CHINA, edge, UnitKind::Apostle),
        Some(apostle)
    );
    assert_eq!(
        power::CityPower::current(r, after, edge).unwrap(),
        prediction.cities[2]
    );
    assert_eq!(
        quote.faith,
        crate::progression::religion::benefits::building_cost(
            r,
            after,
            CHINA,
            edge,
            worship.worship_building.unwrap()
        )
        .ok()
    );
}

#[test]
fn cultural_claim_reallocates_workers_and_unknown_replacement_declines() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let plot = w
        .state()
        .board()
        .geometry()
        .neighborhood(site, 2)
        .find(|&p| {
            let b = w.state().board();
            b.owner(p).is_none() && b.is_passable_land(p)
        })
        .unwrap();
    w.edit_city(home, |c| {
        c.culture_stored = 999;
        c.used_project_charge = true;
        c.next_culture_plot = None;
        c.set_loyalty_q8(90 * 256);
    });
    assert!(economy::border_turns(r, w.state(), home) == Some(1));
    unavailable(w.state());
    w.edit_city(home, |c| c.next_culture_plot = Some(plot));
    w.update_player_sight(CHINA, |p, _, _| {
        p.visible.remove(plot.index());
    });
    unavailable(w.state());
    let mut s = visible(&s);
    let mut w = s.world_mut(&mut context);
    w.edit_city(home, |c| c.worked_plots.clear());
    let forecast = predict(w.state(), None);
    let a = &forecast.activation[0];
    assert_eq!(a.annexed, Some(plot));
    assert_eq!(a.loyalty_q8, 100 * 256);
    assert_eq!(a.worked_plots.len(), 1);
    let mut sim = Simulator::from_snapshot(s);
    sim.finish_activation(ROME);
    let after = sim.state();
    assert_eq!(after.board().city_owner(plot), Some(home));
    let c = after.cities().get(home).unwrap();
    assert!(!c.used_project_charge);
    assert_eq!(c.worked_plots, a.worked_plots);
    assert_eq!(
        power::CityPower::current(r, after, home).unwrap(),
        forecast.cities[0]
    );
}

#[test]
fn queued_rebellion_keeps_regional_yields_for_later_city_then_removes_plant_before_dispatch() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let iz = district(&mut w, home, DistrictKind::IndustrialZone);
    let site = w.state().districts().get(iz).unwrap().plot;
    let other = found(&mut w, site, 5);
    w.add_city_building(home, BuildingKind::Factory);
    w.add_city_building(home, BuildingKind::CoalPowerPlant);
    w.add_city_building(other, BuildingKind::Factory);
    w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Coal.index()] = 2;
    w.edit_city(home, |c| {
        c.set_loyalty_q8(1);
        c.military_loyalty = -40;
    });
    let rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(&mut w);
    let has_free_cities = |s: &GameState| {
        s.players()
            .iter()
            .any(|(_, p)| p.kind == crate::state::PlayerKind::FreeCities && !p.cities.is_empty())
    };
    assert!(!has_free_cities(&s));
    let known = visible(&s);
    let prediction = predict(&known, None);
    assert!(!has_free_cities(&known));
    assert!(prediction.activation[0].rebelled);
    assert_eq!(prediction.activation[1].before_production.city, other);
    assert_eq!(prediction.cities.len(), 1);
    assert_eq!(prediction.cities[0].missing, 2);
    assert!(prediction.deliveries.is_empty());
    assert_eq!(prediction.stock[ResourceKind::Coal.index()], 2);
    assert!(
        power::forecast_order(
            crate::World::from_parts(r, &known, &rt),
            CHINA,
            home,
            Building(BuildingKind::Granary)
        )
        .is_none()
    );
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.runtime_mut().trace = Some(vec![]);
    let mut events = vec![];
    sim.finish_activation(ROME);
    events.extend(sim.runtime_mut().take_trace());
    assert!(
        events
            .iter()
            .any(|e| matches!(e,crate::Observation::CityRebelled{city,..} if *city==home))
    );
    let after = sim.state();
    assert!(has_free_cities(after));
    assert_eq!(capital(after, CHINA), other);
    assert_eq!(
        power::CityPower::current(r, after, other).unwrap(),
        prediction.cities[0]
    );
    assert_eq!(
        after.players().get(CHINA).unwrap().strategic_stock,
        prediction.stock
    );
}

#[test]
fn post_dispatch_order_quotes_recheck_training_population_and_never_probe_a_foreign_center() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let rome = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_city(home, |c| c.food_stored = 1499);
    w.player_mut(CHINA).unwrap().set_gold(500000);
    let rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(&mut w);
    let settler = Unit(UnitKind::Settler);
    assert!(economy::can_produce(r, &s, home, settler).is_err());
    assert!(
        power::forecast_order(crate::World::from_parts(r, &s, &rt), CHINA, rome, settler).is_none()
    );
    let foreign = s.cities().get(rome).unwrap().plot;
    assert!(
        power::forecast_order(
            crate::World::from_parts(r, &s, &rt),
            CHINA,
            home,
            District {
                kind: DistrictKind::Campus,
                plot: foreign
            }
        )
        .is_none()
    );
    let quote =
        power::forecast_order(crate::World::from_parts(r, &s, &rt), CHINA, home, settler).unwrap();
    assert!(quote.producible && quote.affordable_gold);
    assert_eq!(quote.faith, None);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.finish_activation(ROME);
    assert!(economy::can_produce(r, sim.state(), home, settler).is_ok());
    assert_eq!(
        quote.gold,
        economy::gold_purchase_cost_hundredths(r, sim.state(), home, settler)
    );
}

#[test]
fn growth_in_contested_territory_cannot_be_used_to_measure_foreign_population() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let remote = found(&mut w, site, 5);
    lifecycle::ownership::transfer(&mut w, remote, ROME, 100);
    w.set_met(ROME, CHINA);
    w.edit_city(home, |c| {
        c.food_stored = 1499;
        c.set_loyalty_q8(60 * 256);
    });
    for population in [6, 8] {
        w.edit_city(remote, |c| c.population = population);
        let target = w.state().cities().get(remote).unwrap().plot;
        w.update_player_sight(CHINA, |p, _, _| {
            p.visible.remove(target.index());
        });
        let s = w.state();
        assert!(economy::growth_forecast(r, s, home).unwrap().change_q8 > 0);
        unavailable(s);
        assert!(
            power::forecast_order(
                crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
                CHINA,
                home,
                Unit(UnitKind::Settler)
            )
            .is_none()
        );
    }
}
