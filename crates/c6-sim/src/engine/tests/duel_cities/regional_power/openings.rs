//! Queue commands on seed one's actual Chinese settlements. Leave a final
//! credit on each front and activate the player from a JSON checkpoint.
use super::*;
use crate::state::ProductionItem::{Building, District, RepairDistrict, Unit, Wonder};
use crate::{CityOrder, Command};
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind};

fn orders(mut s: GameState, items: &[(CityId, ProductionItem)]) -> GameState {
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(CHINA);
    w.player_mut(CHINA).unwrap().set_gold(100000);
    visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for &(city, item) in items {
        sim.execute(
            CHINA,
            Command::City(CityOrder::SetProduction { city, item }),
        )
        .unwrap();
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(ROME);
    for &(id, item) in items {
        w.edit_city(id, |c| {
            assert_eq!(c.queue[0].item, item);
            c.queue[0].progress = c.queue[0].cost - 1;
        });
    }
    s
}

fn replay(s: &GameState) -> PowerForecast {
    let r = stock_rules();
    let bytes = serde_json::to_vec(s).unwrap();
    let expected = predict(s, None);
    let restored = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(s, &restored);
    assert_eq!(expected, predict(&restored, None));
    let mut sim = Simulator::from_snapshot(restored).with_runtime_verification(true);
    sim.runtime_mut().trace = Some(vec![]);
    let mut events = Vec::new();
    sim.finish_activation(ROME);
    events.extend(sim.runtime_mut().take_trace());
    let after = sim.state();
    sim.runtime().verify_matches_rebuild(after).unwrap();
    let p = after.players().get(CHINA).unwrap();
    assert_eq!(p.power_fuel, expected.fuel);
    assert_eq!(p.strategic_stock, expected.stock);
    let completions: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            crate::Observation::ProductionCompleted { city, item } => Some((*city, *item)),
            _ => None,
        })
        .collect();
    assert_eq!(
        completions,
        expected
            .activation
            .iter()
            .filter_map(|a| Some((a.before_production.city, a.completed?)))
            .collect::<Vec<_>>()
    );
    for (a, power) in expected.activation.iter().zip(&expected.cities) {
        let id = a.before_production.city;
        let c = after.cities().get(id).unwrap();
        assert_eq!(
            (a.population, a.food_stored, a.food_fraction),
            (c.population, c.food_stored, c.food_fraction)
        );
        assert_eq!(a.worked_plots, c.worked_plots);
        assert_eq!(a.housing, economy::city_housing(r, after, id));
        assert_eq!(*power, power::CityPower::current(r, after, id).unwrap());
    }
    expected
}

fn wonder(w: &mut WorldMut<'_>, home: CityId, name: &str) -> ProductionItem {
    let r = stock_rules();
    let def = r.wonders.iter().find(|d| d.key == name).unwrap();
    let adjacent = district(w, home, def.adjacent_district.unwrap());
    let p = w.state().districts().get(adjacent).unwrap().plot;
    let site = w
        .state()
        .cities()
        .get(home)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&q| {
            let b = w.state().board();
            b.geometry().distance(p, q) == 1 && !b.has_structure(q) && b.natural_wonder(q).is_none()
        })
        .unwrap();
    w.set_terrain(site, c6_rules::Terrain::Grassland, false);
    w.set_resource(site, ResourceKind::NONE);
    w.set_feature(site, c6_rules::Feature::None);
    if let Some(k) = def.prereq_civic {
        w.player_mut(CHINA).unwrap().civics.insert(k.index());
    }
    if let Some(k) = def.prereq_tech {
        w.player_mut(CHINA).unwrap().techs.insert(k.index());
    }
    Wonder {
        kind: def.kind,
        plot: site,
    }
}

#[test]
fn angkor_wat_assigns_a_worker_before_the_later_settler_and_provision_establishes_in_time() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, site, 5);
    let wat = wonder(&mut w, home, "angkor_wat");
    // Keep the capital's best jobs within the existing ring. Its two
    // future wonder annexations are deliberately outside the forecast.
    let center = w.state().cities().get(home).unwrap().plot;
    for p in w
        .state()
        .board()
        .geometry()
        .neighborhood(center, 2)
        .collect::<Vec<_>>()
    {
        if w.state().board().owner(p).is_none() {
            w.claim_plot_for_city(home, p);
        }
    }
    w.edit_city(other, |c| {
        c.population = 2;
        c.food_stored = 600;
    });
    economy::reassign_citizens(&mut w, other);
    let settler = Unit(UnitKind::Settler);
    let mut s = orders(s, &[(home, wat), (other, settler)]);
    let initial = economy::city_housing(r, &s, other);
    let normal = replay(&s);
    let a = &normal.activation[1];
    assert_eq!(a.completed, Some(settler));
    assert_eq!(a.housing, initial + 1);
    assert_eq!((a.population, a.worked_plots.len()), (2, 2));
    let mut w = s.world_mut(&mut context);
    promote(&mut w, other, Promotion::Provision);
    w.edit_governors(CHINA, |gov, _| gov.sites[0].2 -= 1);
    let exempt = replay(&s);
    let b = &exempt.activation[1];
    assert_eq!(b.completed, Some(settler));
    assert_eq!((b.population, b.worked_plots.len()), (3, 3));
    assert_eq!(a.before_production, b.before_production);
    assert_ne!(a.before_production.yields, normal.cities[1].yields);
}

#[test]
fn regional_repair_can_finish_a_later_campus_that_would_have_missed_its_last_credit() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let iz = district(&mut w, home, DistrictKind::IndustrialZone);
    let site = w.state().districts().get(iz).unwrap().plot;
    let other = found(&mut w, site, 5);
    w.add_city_building(home, building("workshop"));
    w.add_city_building(home, BuildingKind::Factory);
    w.pillage_building(home, BuildingKind::Factory);
    let player = w.player_mut(CHINA).unwrap();
    player.techs.insert(
        r.building(BuildingKind::Factory)
            .prereq_tech
            .unwrap()
            .index(),
    );
    player.techs.insert(
        r.district(DistrictKind::Campus)
            .prereq_tech
            .unwrap()
            .index(),
    );

    let city = w.state().cities().get(other).unwrap();
    let campus =
        economy::district_sites(r, w.state(), city, w.state().players().get(CHINA).unwrap())
            .find(|item| matches!(item,District{kind,..} if *kind==DistrictKind::Campus))
            .unwrap();
    let repair = RepairBuilding(BuildingKind::Factory);
    let mut s = orders(s, &[(home, repair), (other, campus)]);
    let mut w = s.world_mut(&mut context);
    w.edit_city(home, |c| c.queue[0].progress = 0);
    let slow = predict(w.state(), None).activation[1].production_q8;
    w.edit_city(other, |c| {
        c.queue[0].progress = c.queue[0].cost - (slow * 100 / 256) as i32 - 1
    });
    assert_eq!(replay(&s).activation[1].completed, None);
    s.world_mut(&mut context)
        .edit_city(home, |c| c.queue[0].progress = c.queue[0].cost - 1);
    let fast = replay(&s);
    assert_eq!(fast.activation[0].completed, Some(repair));
    assert!(fast.activation[1].production_q8 > slow);
    assert_eq!(fast.activation[1].completed, Some(campus));
}

#[test]
fn repaired_district_and_new_granary_use_this_turns_food_and_housing() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, site, 5);
    let campus = district(&mut w, home, DistrictKind::Campus);
    w.edit_district(campus, |d| d.pillaged = true);
    w.player_mut(CHINA).unwrap().techs.insert(
        r.district(DistrictKind::Campus)
            .prereq_tech
            .unwrap()
            .index(),
    );
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(TechKind::Pottery.index());
    w.edit_city(other, |c| c.food_stored = 1499);
    let repair = RepairDistrict(campus);
    let granary = Building(BuildingKind::Granary);
    let s = orders(s, &[(home, repair), (other, granary)]);
    let before = economy::growth_forecast(r, &s, other).unwrap();
    let expected = replay(&s);
    assert_eq!(expected.activation[0].completed, Some(repair));
    let a = &expected.activation[1];
    assert_eq!(a.completed, Some(granary));
    assert_eq!(a.housing, economy::city_housing(r, &s, other) + 2);
    assert!(a.food_change_q8 > before.change_q8);
    assert_eq!((a.population, a.worked_plots.len()), (2, 2));
}

#[test]
fn random_wonder_reward_is_never_an_owner_oracle() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let bolshoi = wonder(&mut w, home, "bolshoi_theatre");
    let mut s = orders(s, &[(home, bolshoi)]);
    for seed in [1, 27] {
        *s.world_mut(&mut context).gameplay_rng() = c6_core::StockRng::from_seed(seed);
        let before = s.clone();
        assert!(
            power::forecast(
                crate::World::from_parts(r, &s, &SimRuntime::rebuild(&s)),
                CHINA,
                None
            )
            .is_none()
        );
        assert_eq!(s, before);
    }
    s.world_mut(&mut context)
        .edit_city(home, |c| c.queue[0].progress = 1);
    assert!(predict(&s, None).activation[0].completed.is_none());
}

#[test]
fn first_unit_investments_charge_iron_once_per_city_with_the_established_discount() {
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, site, 5);
    let p = w.player_mut(CHINA).unwrap();
    p.techs.insert(TechKind::IronWorking.index());
    p.strategic_stock[ResourceKind::Iron.index()] = 40;

    promote(&mut w, home, Promotion::BlackMarketeer);
    let item = Unit(UnitKind::Swordsman);
    let mut s = orders(s, &[(home, item), (other, item)]);
    for id in [home, other] {
        s.world_mut(&mut context).edit_city(id, |c| {
            c.queue[0].progress = 0;
            c.production_overflow = 0;
        });
    }
    let forecast = replay(&s);
    assert_eq!(forecast.stock[ResourceKind::Iron.index()], 16);
    assert!(forecast.activation.iter().all(|c| c.completed.is_none()));
}

#[test]
fn a_funded_repair_keeps_a_real_wonder_completion_independent_of_future_draws() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, site, 5);
    let wat = wonder(&mut w, home, "angkor_wat");
    district(&mut w, other, DistrictKind::IndustrialZone);
    w.add_city_building(other, building("workshop"));
    w.add_city_building(other, BuildingKind::Factory);
    w.pillage_building(other, BuildingKind::Factory);
    w.player_mut(CHINA).unwrap().techs.insert(
        r.building(BuildingKind::Factory)
            .prereq_tech
            .unwrap()
            .index(),
    );
    let mut s = orders(s, &[(home, wat)]);
    let repair = RepairBuilding(BuildingKind::Factory);
    let forecast = predict(&s, Some((other, repair)));
    assert_eq!(forecast.activation[0].completed, Some(wat));
    assert_eq!(forecast.activation[1].completed, Some(repair));
    assert_eq!(forecast.activation[1].population, 2);
    let normal = predict(&s, None);
    assert!(normal.activation[1].completed.is_none());
    assert!(forecast.cities[1].yields.production > normal.cities[1].yields.production);
    *s.world_mut(&mut context).gameplay_rng() = c6_core::StockRng::from_seed(983);
    assert_eq!(forecast, predict(&s, Some((other, repair))));
}

mod amenities;
mod budgets;
mod civic_infrastructure;
mod identity;
