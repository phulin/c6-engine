//! Regional effects across seed one's Chinese settlements.
use super::*;
use crate::economy::power::{self, PowerForecast};
use crate::state::ProductionItem::{Project, RepairBuilding};
use c6_core::{BuildingKind, DistrictId, DistrictKind, PlotId};
use c6_core::{ResourceKind, TechKind, UnitKind};
use c6_rules::GovernorPromotion as Promotion;

fn building(key: &str) -> BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn district(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind) -> DistrictId {
    let c = w.state().cities().get(city).unwrap();
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|&p| {
            p != c.plot && w.state().board().district(p).is_none() && !c.worked_plots.contains(&p)
        })
        .unwrap();
    economy::complete_item(w, city, ProductionItem::District { kind, plot });
    w.state().board().district(plot).unwrap()
}
fn found(w: &mut WorldMut<'_>, origin: PlotId, distance: u16) -> CityId {
    let b = w.state().board();
    let g = b.geometry();
    let p = g
        .neighborhood(origin, distance)
        .find(|&p| {
            g.distance(origin, p) == u32::from(distance)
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
fn predict(s: &GameState, order: Option<(CityId, ProductionItem)>) -> PowerForecast {
    let r = stock_rules();
    power::forecast(
        crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
        CHINA,
        order,
    )
    .unwrap()
}
fn promote(w: &mut WorldMut<'_>, city: CityId, title: Promotion) {
    let g = title.governor();
    w.edit_governors(CHINA, |gov, assignments| {
        assignments[g as usize] = city;
        gov.earned[g as usize] |= 1 | title.bit();
        if !gov.sites.iter().any(|(t, _, _)| *t == g) {
            gov.sites.push((g, city, g.turns_to_establish()));
        }
    });
}
fn policy(w: &mut WorldMut<'_>, key: &str) {
    let k = stock_rules()
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    w.player_mut(CHINA).unwrap().active_policies_mut().push(k);
}

#[test]
fn tesla_extends_generation_and_both_buildings_but_coal_copies_only_local_adjacency() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let iz = district(&mut w, home, DistrictKind::IndustrialZone);
    let p = w.state().districts().get(iz).unwrap().plot;
    let edge = found(&mut w, p, 9);
    let far = found(&mut w, p, 10);
    for id in [home, edge, far] {
        w.add_city_building(id, BuildingKind::Factory);
    }
    w.add_city_building(home, BuildingKind::CoalPowerPlant);
    w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Coal.index()] = 2;
    let base = predict(w.state(), None);
    assert_eq!(
        base.cities.iter().map(|c| c.missing).collect::<Vec<_>>(),
        [0, 2, 2]
    );
    w.edit_district(iz, |d| {
        d.extra_regional_range = 3;
        d.extra_regional_production = 2;
    });
    let extended = predict(w.state(), None);
    assert_eq!(
        extended
            .cities
            .iter()
            .map(|c| c.missing)
            .collect::<Vec<_>>(),
        [0, 0, 2]
    );
    assert_eq!(extended.deliveries[1].city, edge);
    assert_eq!(extended.deliveries[1].units, 0);
    assert_eq!(extended.cities[2], base.cities[2]);
    // Factory 3+3+2 replaces a dark 3. The remote coal plant sends
    // Tesla's two points, regardless of local adjacency.
    let delta = extended.cities[1].yields.production - base.cities[1].yields.production;
    assert!((769..=771).contains(&delta), "{delta}");
    let q = w
        .state()
        .board()
        .geometry()
        .neighborhood(p, 1)
        .find(|&q| q != p && w.state().board().district(q).is_none())
        .unwrap();
    w.set_improvement(q, c6_core::ImprovementKind::Quarry);
    policy(&mut w, "craftsmen");
    let adj = economy::district_output(r, w.state(), iz)
        .unwrap()
        .production;
    assert!(adj >= 200);
    let boosted = predict(w.state(), None);
    assert_eq!(boosted.cities[1], extended.cities[1]);
    assert!(boosted.cities[0].yields.production > extended.cities[0].yields.production);
    let original =
        economy::building_output(r, w.state(), home, BuildingKind::CoalPowerPlant).unwrap();
    // Two local adjacency plus two from Tesla. GameAttribute adds
    // floor(1024 * 20 / 100) = 204 ticks before display in hundredths.
    assert_eq!((adj, original.production), (200, 479));
    policy(&mut w, "third_alternative");
    let grant = economy::building_output(r, w.state(), home, BuildingKind::CoalPowerPlant).unwrap();
    assert_eq!((grant.gold, grant.culture), (479, 215));
    assert_eq!(predict(w.state(), None).cities[1], extended.cities[1]);
    w.pillage_building(home, BuildingKind::CoalPowerPlant);
    let dark = predict(w.state(), None);
    assert!(dark.deliveries.is_empty());
    assert!(dark.cities[1].yields.production < extended.cities[1].yields.production);
}

#[test]
fn paxton_and_water_park_overlap_with_power_at_the_source() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ec = district(&mut w, home, DistrictKind::EntertainmentComplex);
    let p = w.state().districts().get(ec).unwrap().plot;
    let other = found(&mut w, p, 9);
    let zoo = building("zoo");
    let stadium = building("stadium");
    let aquarium = building("aquarium");
    let pool = building("aquatics_center");
    let hydro = building("hydroelectric_dam");
    let amenities = |s: &GameState| economy::city_net_amenities(r, s, other);
    let base = amenities(w.state());
    for k in [building("arena"), zoo, stadium, hydro] {
        w.add_city_building(home, k);
    }
    assert_eq!(amenities(w.state()), base);
    w.edit_district(ec, |d| {
        d.extra_regional_range = 3;
        d.extra_regional_entertainment = 1;
    });
    assert_eq!(amenities(w.state()), base + 6);
    district(&mut w, other, r.building(aquarium).district);
    let before = amenities(w.state());
    for k in [aquarium, pool] {
        w.add_city_building(other, k);
    }
    assert_eq!(amenities(w.state()), before + 2);
    w.pillage_building(home, hydro);
    assert_eq!(amenities(w.state()), before);
    w.pillage_building(home, zoo);
    w.player_mut(CHINA)
        .unwrap()
        .civics
        .insert(r.building(zoo).prereq_civic.unwrap().index());
    let repair = predict(w.state(), Some((home, RepairBuilding(zoo))));
    assert_eq!(repair.activation[1].before_production.amenities, before);
    assert_eq!(repair.cities[1].amenities, before);
    assert_eq!(amenities(w.state()), before - 2);
    w.add_city_building(other, hydro);
    assert_eq!(amenities(w.state()), before);
    w.add_city_building(home, hydro);
    assert_eq!(amenities(w.state()), before + 2);
}

#[test]
fn renewable_energy_credits_hydro_gold_and_power_only_while_operating() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let dam = building("hydroelectric_dam");
    district(&mut w, home, r.building(dam).district);
    promote(&mut w, home, Promotion::RenewableEnergy);
    let gold = |s: &GameState| economy::city_yields(r, s, home).gold;
    let before = gold(w.state());
    assert_eq!(
        economy::building_output(r, w.state(), home, dam)
            .unwrap()
            .gold,
        239
    );
    w.add_city_building(home, dam);
    assert_eq!(gold(w.state()), before + 239);
    let biosphere = r
        .wonders
        .iter()
        .find(|d| d.key == "biosphere")
        .unwrap()
        .kind;
    let c = w.state().cities().get(home).unwrap();
    let site = c
        .territory
        .iter()
        .copied()
        .find(|&p| w.state().board().district(p).is_none())
        .unwrap();
    w.complete_wonder(biosphere, home, site);
    assert_eq!(predict(w.state(), None).cities[0].free, 24);
    w.pillage_building(home, dam);
    assert_eq!(gold(w.state()), before);
    assert_eq!(predict(w.state(), None).cities[0].free, 0);
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(r.building(dam).prereq_tech.unwrap().index());
    let restored = predict(w.state(), Some((home, RepairBuilding(dam))));
    assert_eq!(restored.cities[0].free, 24);
    assert_eq!(restored.activation[0].before_production.free, 0);
    assert_eq!(restored.cities[0].yields.gold, before + 239);
}

#[test]
fn logistics_completion_precedes_remote_production_and_dispatch_follows_both_on_replay() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let iz = district(&mut w, home, DistrictKind::IndustrialZone);
    let p = w.state().districts().get(iz).unwrap().plot;
    let remote = found(&mut w, p, 6);
    district(&mut w, remote, DistrictKind::Campus);
    for k in [
        BuildingKind::Factory,
        BuildingKind::CoalPowerPlant,
        BuildingKind::ResearchLab,
    ] {
        w.add_city_building(home, k);
    }
    let project = |key: &str| Project(r.projects.iter().find(|d| d.key == key).unwrap().kind);
    let logistics = project("industrial_zone_logistics");
    let grants = project("campus_research_grants");
    for (id, item) in [(home, logistics), (remote, grants)] {
        economy::queue::place_order(
            &mut w,
            id,
            ProductionOrder {
                item,
                cost: 10000,
                progress: 0,
                fraction: 0,
            },
            false,
        );
    }
    w.edit_city(home, |c| c.queue[0].progress = 9999);
    w.edit_city(remote, |c| {
        c.project_yields_q8[c6_rules::ProjectYield::Science as usize] = 13
    });
    let player = w.player_mut(CHINA).unwrap();
    player.strategic_stock[ResourceKind::Coal.index()] = 2;
    player.set_current_tech(Some(TechKind::Rocketry));
    player.set_gold(100000);
    let research = player.tech_progress_precise(TechKind::Rocketry.index());
    let gold = player.gold_precise();

    visibility::refresh_all(&mut w);
    let forecast = predict(&s, None);
    assert_eq!(forecast, predict(&s, Some((home, logistics))));
    let mut ongoing = s.clone();
    ongoing
        .world_mut(&mut context)
        .edit_city(home, |c| c.queue[0].progress = 0);
    let continuing = predict(&ongoing, None);
    assert_eq!(forecast.opening.income_q8, continuing.opening.income_q8);
    assert!(forecast.activation[0].before_production.by_project);
    assert!(forecast.activation[1].production_q8 < continuing.activation[1].production_q8);
    assert_eq!(forecast.fuel, [(ResourceKind::Coal, 2)]);
    assert_eq!(forecast.cities[0].temporary, 5);
    assert!(
        forecast.cities[1].yields.production
            > forecast.activation[1].before_production.yields.production
    );
    let saved = serde_json::to_vec(&s).unwrap();
    let mut first = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut second = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap())
        .with_runtime_verification(true);
    for sim in [&mut first, &mut second] {
        sim.finish_activation(ROME);
        let state = sim.state();
        let player = state.players().get(CHINA).unwrap();
        assert_eq!(
            player.tech_progress_precise(TechKind::Rocketry.index()) - research,
            forecast.opening.income_q8.science * crate::state::income::TICK
        );
        assert_eq!(
            player.gold_precise() - gold,
            forecast.opening.net_gold_precise
        );
        assert_eq!(player.power_fuel, forecast.fuel);
        let c = state.cities().get(remote).unwrap();
        assert_eq!(
            i64::from(c.queue[0].progress) * 64 + i64::from(c.queue[0].fraction),
            forecast.activation[1].production_q8 * 25
        );
        assert_eq!(
            c.project_yields_q8[c6_rules::ProjectYield::Science as usize] as i64,
            forecast.activation[1].production_q8 * 38 / 256
        );
        sim.runtime().verify_matches_rebuild(state).unwrap();
    }
    assert_eq!(first.state(), second.state());
}

#[test]
fn magnus_stacks_both_factories_and_plants_while_science_still_uses_the_best_source() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, center, 5);
    for city in [home, other] {
        district(&mut w, city, DistrictKind::IndustrialZone);
        w.add_city_building(city, BuildingKind::Factory);
    }
    w.add_city_building(home, BuildingKind::OilPowerPlant);
    w.add_city_building(other, BuildingKind::NuclearPowerPlant);
    let ordinary = predict(w.state(), None);
    promote(&mut w, home, Promotion::Industrialist);
    let industrial = predict(w.state(), None);
    assert_eq!(industrial.cities[1], ordinary.cities[1]);
    // Local oil at 3+2 displaces the 4 from the remote reactor.
    let base = ordinary.activation[0].production_q8;
    let boosted = industrial.activation[0].production_q8;
    let rate = |n: i64| n * 256 + n * 256 / 5;
    let raw = base * 5 / 6;
    let whole = (raw + 128) / 256;
    assert_eq!(base, rate(whole));
    assert_eq!(boosted, rate(whole + 1));
    promote(&mut w, home, Promotion::VerticalIntegration);
    let stacked = predict(w.state(), None);
    assert_eq!(stacked.activation[0].production_q8, rate(whole + 1 + 3 + 4));
    assert_eq!(stacked.cities[1], ordinary.cities[1]);
    w.remove_city_building(home, BuildingKind::OilPowerPlant);
    w.add_city_building(home, BuildingKind::NuclearPowerPlant);
    let reactors = predict(w.state(), None);
    assert_eq!(
        reactors.activation[0].production_q8,
        rate(whole + 1 + 3 + 4 + 1)
    );
    assert_eq!(
        reactors.opening.income_q8.science,
        ordinary.opening.income_q8.science
    );
    // One uranium dispatch pays for both hosts. Losing both reactors
    // cuts production and science while the factories still operate.
    w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Uranium.index()] = 1;
    let powered = predict(w.state(), None);
    assert_eq!(powered.fuel, [(ResourceKind::Uranium, 1)]);
    assert_eq!(
        powered.cities[0].yields.production,
        (rate(whole + 15) * 100 / 256) as i32
    );
    for city in [home, other] {
        w.pillage_building(city, BuildingKind::NuclearPowerPlant);
    }
    let dark = predict(w.state(), None);
    assert!(dark.deliveries.is_empty());
    assert!(dark.opening.income_q8.science < reactors.opening.income_q8.science);
    assert_eq!(dark.activation[0].production_q8, rate(whole - 1));
    assert_eq!(
        dark.cities[0].required,
        r.building(BuildingKind::Factory).power_demand
    );
}

#[test]
fn shortage_does_not_reprice_the_opening_or_repeat_last_turns_project_credit() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    district(&mut w, home, DistrictKind::IndustrialZone);
    district(&mut w, home, DistrictKind::Campus);
    for k in [
        BuildingKind::Factory,
        BuildingKind::CoalPowerPlant,
        BuildingKind::ResearchLab,
    ] {
        w.add_city_building(home, k);
    }
    w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Coal.index()] = 3;
    power::settle(&mut w, CHINA);
    let item = Project(
        r.projects
            .iter()
            .find(|d| d.key == "campus_research_grants")
            .unwrap()
            .kind,
    );
    economy::queue::place_order(
        &mut w,
        home,
        ProductionOrder {
            item,
            cost: 10000,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    let normal = predict(w.state(), None);
    assert_eq!(normal.activation[0].before_production.temporary, 5);
    assert_eq!(
        (normal.cities[0].temporary, normal.cities[0].missing),
        (4, 1)
    );
    w.edit_city(home, |c| {
        c.project_yields_q8[c6_rules::ProjectYield::Science as usize] = 512
    });
    let pulse = predict(w.state(), None);
    assert!(pulse.opening.income_q8.science > normal.opening.income_q8.science);
    assert_eq!(pulse.cities, normal.cities);
    assert_eq!(pulse.net_yields, normal.net_yields);
    w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Coal.index()] = 2;
    let restored = predict(w.state(), None);
    assert_eq!(restored.opening.income_q8, pulse.opening.income_q8);
    assert_eq!(restored.activation, pulse.activation);
    assert_eq!(restored.cities[0].missing, 0);
    assert!(restored.net_yields.science > pulse.net_yields.science);
    assert!(restored.net_yields.production > pulse.net_yields.production);
}

mod building_lines;
mod openings;

mod science;

#[test]
fn last_coal_after_naval_upkeep_crosses_the_second_sea_threshold_on_wrap() {
    use crate::climate;
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(30);
    let iz = district(&mut w, home, DistrictKind::IndustrialZone);
    let site = w.state().districts().get(iz).unwrap().plot;
    let remote = found(&mut w, site, 6);
    for k in [BuildingKind::Factory, BuildingKind::CoalPowerPlant] {
        w.add_city_building(home, k);
    }
    w.pillage_building(home, BuildingKind::Factory);
    for k in [BuildingKind::Factory, BuildingKind::ResearchLab] {
        w.add_city_building(remote, k);
    }
    promote(&mut w, remote, Promotion::Industrialist);
    w.edit_governors(CHINA, |g, _| g.sites[0].2 -= 1);
    let sea = w
        .state()
        .board()
        .geometry()
        .neighborhood(site, 12)
        .find(|&p| w.state().board().is_navigable_water(p) && w.state().board().owner(p).is_none())
        .unwrap();
    let ship = spawn_unit(&mut w, CHINA, UnitKind::Ironclad, sea, None);
    w.player_mut(CHINA).unwrap().set_gold(100000);
    w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Coal.index()] = 2;
    // 285 coal at 3280 each leave 934 footprint units before the 20% discount.
    climate::consume(
        &mut w,
        CHINA,
        ResourceKind::Coal,
        285,
        climate::Usage::Power,
    );
    climate::advance(&mut w);
    assert_eq!(w.state().climate().phase, 1);
    assert_eq!(
        w.state().climate().total_co2(r, w.state().game_speed()),
        747
    );
    visibility::refresh_all(&mut w);
    let mut live = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut resumed = super::climate_duel::checkpoint(live.state());
    for sim in [&mut live, &mut resumed] {
        sim.finish_activation(ROME);
        let s = sim.state();
        let player = s.players().get(CHINA).unwrap();
        assert_eq!(s.units().get(ship).unwrap().fuel_penalty, 0);
        assert_eq!(player.strategic_amount(ResourceKind::Coal), 0);
        assert_eq!(player.power_fuel, [(ResourceKind::Coal, 1)]);
        assert_eq!(s.cities().get(remote).unwrap().temporary_power(), 5);
        let fuel = &s.climate().account(CHINA).unwrap().fuels[0];
        assert_eq!((fuel.turn.raw_q8, fuel.turn.weighted_q8), (512, 384));
        assert_eq!(s.climate().phase, 1);
    }
    assert_eq!(live.state(), resumed.state());
    resumed = super::climate_duel::checkpoint(live.state());
    for sim in [&mut live, &mut resumed] {
        sim.runtime_mut().trace = Some(vec![]);
        let mut events = vec![];
        for _ in 0..sim.state().players().slot_count() {
            if sim.state().active_player() == ROME {
                break;
            }
            sim.finish_activation(sim.state().active_player());
            events.extend(sim.runtime_mut().take_trace());
        }

        assert!(
            !events
                .iter()
                .any(|x| matches!(x, crate::Observation::Disaster(_)))
        );
        assert!(sim.state().board().flooded_count() > 0);
        sim.finish_activation(ROME);
        let s = sim.state();
        assert_eq!(s.units().get(ship).unwrap().fuel_penalty, 20);
        assert_eq!(s.cities().get(remote).unwrap().temporary_power(), 0);
        assert_eq!(s.climate().account(CHINA).unwrap().fuels[0].turn.raw_q8, 0);
    }
    assert_eq!(live.state(), resumed.state());
}

#[test]
fn shortage_notice_after_partial_dispatch_observes_cooldown_and_project_power() {
    use crate::Notice;
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    w.runtime_mut().collect_notices_for(CHINA);
    district(&mut w, home, DistrictKind::IndustrialZone);
    district(&mut w, home, DistrictKind::Campus);
    for k in [
        BuildingKind::Factory,
        BuildingKind::CoalPowerPlant,
        BuildingKind::ResearchLab,
    ] {
        w.add_city_building(home, k);
    }
    let project = r
        .projects
        .iter()
        .find(|p| p.activity.as_ref().is_some_and(|a| a.fully_powered))
        .unwrap();
    let mut notices = vec![];
    for turn in [9, 10, 11, 19, 20, 21, 30, 31] {
        w.set_turn(turn);
        if turn == 20 {
            w.edit_city(home, |c| {
                c.queue.push(ProductionOrder {
                    item: Project(project.kind),
                    cost: 10000,
                    progress: 0,
                    fraction: 0,
                })
            });
        } else if turn == 21 {
            w.edit_city(home, |c| c.queue.clear());
        }
        w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Coal.index()] = 1;
        power::dispatch(&mut w, CHINA, None);
        notices.extend(
            w.runtime_mut()
                .take_notices()
                .into_iter()
                .filter(|e| matches!(e, crate::Notice::CityUnpowered { .. }))
                .map(|e| (turn, e)),
        );
    }
    let warning = Notice::CityUnpowered {
        city: home,
        required: 5,
        supplied: 4,
    };
    assert_eq!(
        notices,
        [
            (10, warning.clone()),
            (21, warning.clone()),
            (31, warning.clone())
        ]
    );
    w.set_turn(41);
    w.player_mut(CHINA).unwrap().strategic_stock[ResourceKind::Coal.index()] = 1;
    let forecast = predict(w.state(), None);
    assert_eq!(forecast.cities[0].last_power_notice, 41);
    assert_eq!(w.state().cities().get(home).unwrap().last_power_notice, 31);
    let mut sim =
        Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap())
            .with_runtime_verification(true);
    sim.runtime_mut().collect_notices_for(CHINA);
    let mut events = vec![];
    sim.finish_activation(ROME);
    events.extend(sim.runtime_mut().take_notices());
    assert!(events.contains(&warning));
    assert_eq!(
        sim.state().cities().get(home).unwrap().last_power_notice,
        41
    );
}

#[test]
fn late_lab_gets_its_power_bonus_until_activation_or_a_source_change() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    district(&mut w, home, DistrictKind::Campus);
    for k in [
        BuildingKind::Library,
        BuildingKind::University,
        BuildingKind::ResearchLab,
    ] {
        economy::create_building(&mut w, home, k);
    }
    let mut restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(&restored, w.state());
    let panel = |s: &GameState| power::CityPower::current(r, s, home).unwrap();
    assert_eq!(panel(&restored).required, 0);
    let forecast = predict(&restored, None);
    assert_eq!(forecast.activation[0].before_production.required, 0);
    assert_eq!(forecast.cities[0].missing, 3);
    let before = panel(&restored).yields.science;
    let mut w = restored.world_mut(&mut context);
    let output =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), home);
    economy::finish_city(&mut w, home, output);
    assert_eq!(panel(w.state()).missing, 3);
    assert!(panel(w.state()).yields.science < before);
    crate::progression::government::pillage_building(&mut w, home, BuildingKind::ResearchLab);
    assert_eq!(panel(w.state()).missing, 3);
    economy::complete_item(&mut w, home, RepairBuilding(BuildingKind::ResearchLab));
    assert_eq!(panel(w.state()).missing, 3);
    assert!(
        w.state()
            .cities()
            .get(home)
            .unwrap()
            .pending_power_changes
            .is_empty()
    );

    let mut w = s.world_mut(&mut context);
    let hydro = building("hydroelectric_dam");
    district(&mut w, home, r.building(hydro).district);
    economy::create_building(&mut w, home, hydro);
    let p = panel(w.state());
    assert_eq!((p.free, p.required, p.missing), (6, 3, 0));
}

#[test]
fn late_factory_waits_for_a_government_that_changes_power() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    district(&mut w, home, DistrictKind::IndustrialZone);
    economy::create_building(&mut w, home, BuildingKind::Factory);
    for (gov, demand, free) in [
        (c6_core::GovernmentKind::DigitalDemocracy, 0, 0),
        (
            r.governments
                .iter()
                .find(|g| g.key == "synthetic_technocracy")
                .unwrap()
                .kind,
            2,
            3,
        ),
    ] {
        crate::progression::government::adopt(&mut w, CHINA, gov);
        let panel = power::CityPower::current(r, w.state(), home).unwrap();
        assert_eq!((panel.required, panel.free), (demand, free));
    }
}

#[test]
fn cardiff_recalculates_on_harbor_changes_and_shared_patronage() {
    use crate::state::diplomacy::{Deal, Terms};
    use c6_rules::Alliance;
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let minor = PlayerId::new(2);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(minor).unwrap().city_state = Some(CityState::Cardiff);
    w.set_met(ROME, minor);
    w.set_met(CHINA, minor);
    w.add_envoys(ROME, minor, 3);
    w.set_met(ROME, CHINA);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        terms: Terms {
            alliance: Some(Alliance::Economic),
            ..Default::default()
        },
        active: true,
        expires: 31,
    });
    w.set_alliance_points(ROME, CHINA, 959);
    let panel = |w: &WorldMut<'_>| {
        let p = power::CityPower::current(r, w.state(), home).unwrap();
        (p.free, p.required, p.missing)
    };
    economy::create_building(&mut w, home, BuildingKind::ResearchLab);
    economy::create_building(&mut w, home, BuildingKind::Lighthouse);
    assert_eq!(panel(&w), (0, 0, 0));
    diplomacy::deals::start_round(&mut w);
    assert_eq!(panel(&w), (2, 3, 1));
    assert!(w.state().cities().get(home).unwrap().ever_generated_power);
    economy::create_building(&mut w, home, BuildingKind::Factory);
    economy::create_building(&mut w, home, BuildingKind::Shipyard);
    assert_eq!(panel(&w), (4, 5, 1));
    let pillage = crate::progression::government::pillage_building;
    pillage(&mut w, home, BuildingKind::ResearchLab);
    pillage(&mut w, home, BuildingKind::Shipyard);
    assert_eq!(panel(&w), (2, 2, 0));
    economy::create_building(&mut w, home, BuildingKind::ResearchLab);
    economy::create_building(&mut w, home, BuildingKind::Shipyard);
    assert_eq!(panel(&w), (4, 5, 1));
    pillage(&mut w, home, BuildingKind::Factory);
    w.set_turn(32);
    diplomacy::deals::start_round(&mut w);
    assert_eq!(panel(&w), (0, 3, 3));
}
