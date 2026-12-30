//! Allocation callbacks, regional entertainment and Growth on seed one's Duel.
use super::*;
use crate::progression::parks;
use crate::state::{
    congress::{Resolution, Target},
    diplomacy::{Deal, Payment, Terms},
    works::Park,
};
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind, UnitKind};

fn checkpoint(s: &GameState) -> GameState {
    let restored = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(s, &restored);
    restored
}

fn outpost(w: &mut WorldMut<'_>, origin: PlotId, min: u32) -> CityId {
    let b = w.state().board();
    let g = b.geometry();
    let p = g
        .neighborhood(origin, 18)
        .find(|&p| {
            g.distance(origin, p) >= min
                && b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.resource(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
                && w.state()
                    .cities()
                    .iter()
                    .all(|(_, c)| g.distance(c.plot, p) >= 4)
        })
        .unwrap();
    let settler = spawn_unit(w, CHINA, UnitKind::Settler, p, None);
    lifecycle::apply_found_city(w, CHINA, settler, p, String::new())
}

fn grants(s: &GameState) -> Vec<i16> {
    s.players()
        .get(CHINA)
        .unwrap()
        .cities_in_slot_order()
        .map(|id| s.cities().get(id).unwrap().luxury_amenities)
        .collect()
}

#[test]
fn recycled_slots_break_ties_and_only_resource_changes_redistribute() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), CHINA);
    let p = w.state().cities().get(home).unwrap().plot;
    let lost = outpost(&mut w, p, 4);
    let tail = [(); 4].map(|_| outpost(&mut w, p, 4));
    lifecycle::ownership::transfer(&mut w, lost, ROME, 100);
    let replacement = outpost(&mut w, p, 4);
    assert_eq!(
        w.state()
            .players()
            .get(CHINA)
            .unwrap()
            .cities_in_slot_order()
            .nth(1),
        Some(replacement)
    );
    w.edit_city(home, |c| c.population = 5);
    *w.player_mut(CHINA).unwrap().free_luxuries_mut() =
        vec![(ResourceKind::Jeans, 3), (ResourceKind::Toys, 1)];
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(grants(w.state()), [2, 2, 1, 1, 1, 1]);
    assert_eq!(
        w.state()
            .cities()
            .get(replacement)
            .unwrap()
            .luxury_amenities,
        2
    );
    // A newly active local venue changes net happiness immediately.
    // There is no ChangeResourceAmount until the city center connects stone.
    w.add_city_building(replacement, building("arena"));
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(grants(w.state()), [2, 2, 1, 1, 1, 1]);
    let mut s = checkpoint(w.state());
    let mut w = s.world_mut(&mut context);
    let plot = w.state().cities().get(tail[0]).unwrap().plot;
    w.set_resource(plot, ResourceKind::Stone);
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(grants(w.state()), [2, 0, 2, 2, 1, 1]);
    w.player_mut(CHINA)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Perfume, 2));
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(grants(w.state()), [3, 1, 3, 3, 2, 2]);
}

#[test]
fn signed_export_shortfall_counts_only_under_uncapped_luxury_policy() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), CHINA);
    let p = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, p, 5);
    let from = PlayerId::new(2);
    for (sender, receiver, n) in [(CHINA, ROME, 1), (from, CHINA, 2)] {
        w.add_deal(Deal {
            from: sender,
            to: receiver,
            active: true,
            expires: 31,
            terms: Terms {
                give: Payment {
                    resources: vec![(ResourceKind::Silk, n)],
                    ..Default::default()
                },
                ..Default::default()
            },
        });
    }
    // The exporter lost its plantation but still gets two imported copies.
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(grants(w.state()), [1, 1]);
    let policy = |w: &mut WorldMut<'_>, support| {
        w.edit_congress(|c| {
            c.resolutions = vec![Resolution {
                target: Target::Luxury(ResourceKind::Silk),
                support,
            }]
        });
        economy::allocate_luxuries(w, CHINA);
    };
    policy(&mut w, true);
    assert_eq!(grants(w.state()), [1, 1]);
    let center = w.state().cities().get(other).unwrap().plot;
    w.set_resource(center, ResourceKind::Silk);
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(grants(w.state()), [4, 4]);
    policy(&mut w, false);
    assert_eq!(grants(w.state()), [0, 0]);
    let s = checkpoint(w.state());
    let count =
        economy::luxuries::supply(r, &s, s.players().get(CHINA).unwrap(), ResourceKind::Silk)
            .unwrap();
    assert_eq!(
        (count.available(), count.imported, count.exported),
        (0, 2, 1)
    );
}

#[test]
fn park_grant_follows_distribution_and_precedes_growth_and_unit_maintenance() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, p, 5);
    let north = w
        .state()
        .board()
        .geometry()
        .neighborhood(p, 3)
        .find(|&q| {
            parks::site(w.state(), q).is_some_and(|plots| {
                plots.iter().all(|&site| {
                    let b = w.state().board();
                    b.owner(site).is_none_or(|owner| owner == CHINA) && b.district(site).is_none()
                })
            })
        })
        .unwrap();
    let plots = parks::site(w.state(), north).unwrap();
    for q in plots {
        w.claim_plot_for_city(home, q);
    }
    w.create_park(Park {
        city: home,
        founder: CHINA,
        plots,
    });
    assert_eq!(parks::amenities(w.state(), home), 2);
    assert_eq!(economy::city_net_amenities(r, w.state(), home), 1);
    let s = orders(s, &[]);
    let f = replay(&s);
    let before = &f.activation[0].before_production;
    assert_eq!((before.park_amenities, before.amenities), (2, 3));
    assert_eq!(f.cities[1].park_amenities, 1);
    let mut s = checkpoint(&s);
    let mut w = s.world_mut(&mut context);
    parks::settle(&mut w, CHINA);
    assert_eq!(economy::city_net_amenities(r, w.state(), other), 0);
    lifecycle::ownership::transfer(&mut w, home, ROME, 50);
    assert_eq!(w.state().cities().get(home).unwrap().park_amenities, 0);
    assert_eq!(w.state().cities().get(other).unwrap().park_amenities, 1);
    parks::settle(&mut w, CHINA);
    assert_eq!(w.state().cities().get(other).unwrap().park_amenities, 0);
    parks::settle(&mut w, ROME);
    assert_eq!(w.state().cities().get(home).unwrap().park_amenities, 2);
    assert!(
        w.state()
            .cities()
            .get(other)
            .unwrap()
            .has_building(BuildingKind::Palace)
    );
}

#[test]
fn fuel_debit_sees_previous_deliveries_and_resets_yesterdays_stadium_power() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ec = district(&mut w, home, DistrictKind::EntertainmentComplex);
    let origin = w.state().districts().get(ec).unwrap().plot;
    district(&mut w, home, DistrictKind::IndustrialZone);
    w.add_city_building(home, BuildingKind::CoalPowerPlant);
    w.add_city_building(home, building("stadium"));
    w.edit_city(home, |c| c.population = 9);
    for _ in 0..4 {
        outpost(&mut w, origin, 8);
    }
    w.player_mut(CHINA)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Toys, 1));
    for _ in 0..3 {
        w.player_mut(CHINA).unwrap().strategic_stock_mut()[ResourceKind::Coal.index()] = 1;
        power::settle(&mut w, CHINA);
        assert_eq!(grants(w.state()), [1, 1, 1, 1, 0]);
        assert_eq!(economy::city_net_amenities(r, w.state(), home), 2);
        economy::allocate_luxuries(&mut w, CHINA);
        assert_eq!(grants(w.state()), [0, 1, 1, 1, 1]);
    }
}

#[test]
fn damaged_entertainment_and_regional_wonders_follow_the_captured_host() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(home).unwrap().plot;
    let host = found(&mut w, center, 4);
    let ec = district(&mut w, host, DistrictKind::EntertainmentComplex);
    district(
        &mut w,
        host,
        r.building(building("hydroelectric_dam")).district,
    );
    let zoo = building("zoo");
    let stadium = building("stadium");
    let venue = w
        .state()
        .cities()
        .get(host)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&q| w.state().board().district(q).is_none())
        .unwrap();
    let colosseum = r
        .wonders
        .iter()
        .find(|d| d.key == "colosseum")
        .unwrap()
        .kind;
    let net = |s: &GameState| economy::city_net_amenities(r, s, home);
    let base = net(w.state());
    w.complete_wonder(colosseum, host, venue);
    for k in [zoo, stadium, building("hydroelectric_dam")] {
        w.add_city_building(host, k);
    }
    w.edit_district(ec, |d| d.extra_regional_entertainment = 1);
    assert_eq!(net(w.state()), base + 8);
    w.pillage_building(host, zoo);
    economy::wonders::set_damage(&mut w, venue, true);
    lifecycle::ownership::transfer(&mut w, host, ROME, 50);
    assert_eq!(net(w.state()), base);
    lifecycle::ownership::transfer(&mut w, host, CHINA, 100);
    let mut s = checkpoint(w.state());
    let mut w = s.world_mut(&mut context);
    assert_eq!(net(w.state()), base + 3);
    for _ in 0..3 {
        economy::wonders::set_damage(&mut w, venue, false);
        w.add_city_building(host, zoo);
        assert_eq!(net(w.state()), base + 6);
        for _ in 0..2 {
            economy::wonders::set_damage(&mut w, venue, true);
            w.pillage_building(host, zoo);
        }
        assert_eq!(net(w.state()), base + 3);
    }
}

#[test]
fn unrest_and_revolt_stop_growth_and_reduce_yields_and_loyalty() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_city_building(home, BuildingKind::Granary);
    let rt = SimRuntime::rebuild(w.state());
    let loyalty = |s: &GameState| {
        diplomacy::loyalty::loyalty_per_turn_q8(crate::World::from_parts(r, s, &rt), home)
    };
    let base = loyalty(w.state());
    let mut last = economy::city_yields(r, w.state(), home);
    for deficit in [5, 7] {
        w.edit_city(home, |c| c.weariness_amenities = deficit + 1);
        let s = w.state();
        let rate = economy::growth_forecast(r, s, home).unwrap();
        assert!(rate.surplus_q8 > 0);
        assert_eq!(rate.change_q8, 0);
        assert_eq!(loyalty(s), base - 6 * 256);
        let income = economy::city_yields(r, s, home);
        assert_eq!(income.food, last.food);
        assert!(income.production < last.production && income.science < last.science);
        last = income;
    }
}

#[test]
fn later_conversion_includes_the_first_stadium_even_when_remaining_stock_is_zero() {
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ec = district(&mut w, home, DistrictKind::EntertainmentComplex);
    let origin = w.state().districts().get(ec).unwrap().plot;
    let near = found(&mut w, origin, 4);
    district(&mut w, home, DistrictKind::IndustrialZone);
    w.add_city_building(home, BuildingKind::CoalPowerPlant);
    w.add_city_building(home, building("stadium"));
    // 2 coal power left after the stadium. The next city needs 3.
    w.add_city_building(near, BuildingKind::ResearchLab);
    w.edit_city(home, |c| c.population = 9);
    w.edit_city(near, |c| c.population = 5);
    for _ in 0..3 {
        outpost(&mut w, origin, 8);
    }
    w.player_mut(CHINA)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Toys, 1));
    economy::allocate_luxuries(&mut w, CHINA);
    assert_eq!(grants(w.state()), [1, 1, 1, 1, 0]);
    for fuel in [1, 2] {
        w.player_mut(CHINA).unwrap().strategic_stock_mut()[ResourceKind::Coal.index()] = fuel;
        power::settle(&mut w, CHINA);
        assert_eq!(
            w.state().cities().get(near).unwrap().temporary_power(),
            if fuel == 1 { 2 } else { 3 }
        );
        assert_eq!(grants(w.state()), [0, 1, 1, 1, 1]);
    }
}

#[test]
fn fuel_upkeep_even_with_no_stock_reallocates_after_new_park_grants() {
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(home).unwrap().plot;
    w.edit_city(home, |c| c.population = 5);
    for _ in 0..4 {
        outpost(&mut w, center, 4);
    }
    let plots = parks::site(w.state(), center).unwrap();
    w.create_park(Park {
        founder: CHINA,
        city: home,
        plots,
    });
    w.player_mut(CHINA)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Toys, 1));
    economy::allocate_luxuries(&mut w, CHINA);
    parks::settle(&mut w, CHINA);
    power::military_upkeep(&mut w, CHINA);
    assert_eq!(grants(w.state()), [1, 1, 1, 1, 0]);
    spawn_unit(&mut w, CHINA, UnitKind::Infantry, center, None);
    power::military_upkeep(&mut w, CHINA);
    assert_eq!(grants(w.state()), [0, 1, 1, 1, 1]);
}

#[test]
fn city_repair_reallocates_before_the_next_order_and_expiry_waits_for_a_resource_signal() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), CHINA);
    let center = w.state().cities().get(home).unwrap().plot;
    let host = outpost(&mut w, center, 4);
    let campus = district(&mut w, host, DistrictKind::Campus);
    let plot = w.state().districts().get(campus).unwrap().plot;
    w.player_mut(CHINA)
        .unwrap()
        .insert_tech(r.district(DistrictKind::Campus).prereq_tech.unwrap());
    w.set_resource(plot, ResourceKind::Silk);
    w.player_mut(CHINA)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Silk, 1));
    w.edit_congress(|c| {
        c.resolutions = vec![Resolution {
            target: Target::Luxury(ResourceKind::Silk),
            support: true,
        }]
    });
    economy::allocate_luxuries(&mut w, CHINA);
    assert_eq!(grants(w.state()), [4, 4]);
    crate::disasters::pillage_district(&mut w, campus);
    assert_eq!(grants(w.state()), [1, 1]);
    let repair = ProductionItem::RepairDistrict(campus);
    let cost = economy::city_production_cost_hundredths(
        r,
        w.state(),
        w.state().cities().get(host).unwrap(),
        repair,
    );
    economy::queue::place_order(
        &mut w,
        host,
        ProductionOrder {
            item: repair,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    let mut s = checkpoint(w.state());
    let mut w = s.world_mut(&mut context);
    assert_eq!(economy::credit_production(&mut w, host, cost), Some(repair));
    assert_eq!(grants(w.state()), [4, 4]);
    diplomacy::congress::resolve(&mut w, &mut Vec::new());
    assert!(w.state().congress().resolutions.is_empty());
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(grants(w.state()), [4, 4]);
    let mut s = checkpoint(w.state());
    let mut w = s.world_mut(&mut context);
    crate::disasters::pillage_district(&mut w, campus);
    assert_eq!(grants(w.state()), [1, 1]);
    economy::complete_item(&mut w, host, repair);
    assert_eq!(grants(w.state()), [1, 1]);
    w.player_mut(CHINA).unwrap().free_luxuries_mut().clear();
    economy::reconcile_resource_changes(&mut w);
    lifecycle::ownership::transfer(&mut w, host, ROME, 100);
    assert_eq!(grants(w.state()), [0]);
    assert_eq!(w.state().cities().get(host).unwrap().luxury_amenities, 1);
    lifecycle::ownership::transfer(&mut w, host, CHINA, 100);
    assert_eq!(grants(w.state()), [1, 1]);
}

#[test]
fn strategic_upgrade_reallocates_luxuries_even_when_the_resource_cost_is_zero() {
    use crate::{Command, UnitOrder};
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), CHINA);
    let center = w.state().cities().get(home).unwrap().plot;
    let cities = std::array::from_fn::<_, 6, _>(|j| {
        if j == 0 {
            home
        } else {
            outpost(&mut w, center, 4)
        }
    });
    // GOTM 222's six founded cities at T140 and T211. Isolate their
    // demand with one ordinary luxury and the capital's Palace and Dam.
    district(
        &mut w,
        home,
        r.building(building("hydroelectric_dam")).district,
    );
    for (id, population) in cities.into_iter().zip([10, 11, 8, 7, 3, 5]) {
        w.edit_city(id, |c| c.population = population);
    }
    w.player_mut(CHINA)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Silk, 1));
    economy::allocate_luxuries(&mut w, CHINA);
    let early = [0, 1, 1, 1, 0, 1];
    assert_eq!(grants(w.state()), early);
    for (id, population) in cities.into_iter().zip([18, 18, 12, 11, 7, 10]) {
        w.edit_city(id, |c| c.population = population);
    }
    w.set_active_player(CHINA);
    let plot = w
        .state()
        .board()
        .geometry()
        .neighborhood(center, 1)
        .find(|&p| {
            w.state().board().owner(p) == Some(CHINA)
                && w.state().board().is_passable_land(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    for (source, target, cost) in [
        ("knight", "cuirassier", 0),
        ("musketman", "line_infantry", 0),
        ("bombard", "artillery", 1),
        ("archer", "crossbowman", 0),
    ] {
        let def = |key: &str| r.units.iter().find(|d| d.key == key).unwrap();
        let next = def(target);
        let mut state = checkpoint(&s);
        let mut w = state.world_mut(&mut context);
        let mut owner = w.player_mut(CHINA).unwrap();
        owner.insert_tech(next.prereq_tech.unwrap());
        owner.set_gold(100000);
        if let Some(k) = next.prereq_resource {
            owner.strategic_stock_mut()[k.index()] = cost;
        }
        let unit = spawn_unit(&mut w, CHINA, def(source).kind, plot, None);
        let plan = economy::actions::prepare_upgrade(r, &state, CHINA, unit).unwrap();
        assert_eq!(plan.next_kind, next.kind);
        assert_eq!(
            plan.resource,
            next.prereq_resource.filter(|_| cost > 0).map(|k| (k, cost))
        );
        assert_eq!(grants(&state), early);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        sim.execute(CHINA, Command::Unit(UnitOrder::UpgradeUnit { unit }))
            .unwrap();
        let expected = if next.prereq_resource.is_some() {
            [1, 1, 1, 1, 0, 0]
        } else {
            early
        };
        assert_eq!(grants(sim.state()), expected, "{source}");
        assert!(
            sim.state()
                .players()
                .get(CHINA)
                .unwrap()
                .strategic_stock
                .iter()
                .all(|&n| n == 0)
        );
    }
}

#[test]
fn builder_connects_and_disconnects_luxury_before_finishing_moves() {
    use crate::economy::actions::{BuilderAction, apply_builder_action, prepare_builder_action};
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), CHINA);
    let city = w.state().cities().get(home).unwrap();
    let site = city
        .territory
        .iter()
        .copied()
        .find(|&p| {
            let b = w.state().board();
            b.is_passable_land(p)
                && b.resource(p).is_none()
                && b.district(p).is_none()
                && b.improvement(p).is_none()
        })
        .unwrap();
    w.set_feature(site, c6_rules::Feature::None);
    w.set_terrain(site, c6_rules::Terrain::Grassland, true);
    w.set_resource(site, ResourceKind::Diamonds);
    w.player_mut(CHINA)
        .unwrap()
        .insert_tech(c6_core::TechKind::Mining);
    let builder = spawn_unit(&mut w, CHINA, UnitKind::Builder, site, None);
    economy::reconcile_luxury_amenities(&mut w);
    assert_eq!(grants(w.state()), [0]);
    let moves = w.state().units().get(builder).unwrap().movement;
    assert_eq!(
        economy::can_build_improvement(r, w.state(), CHINA, builder, ImprovementKind::Mine),
        Ok(site)
    );
    economy::apply_build_improvement(&mut w, builder, site, ImprovementKind::Mine);
    assert_eq!(grants(w.state()), [1]);
    w.edit_unit(builder, |u| u.movement = moves);
    let plan = prepare_builder_action(
        r,
        w.state(),
        CHINA,
        builder,
        BuilderAction::RemoveImprovement,
    )
    .unwrap();
    apply_builder_action(&mut w, CHINA, plan);
    assert_eq!(grants(w.state()), [0]);
}
