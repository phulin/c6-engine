//! T218 supply experiment. The archived counters constrain total launches
//! and closing demand. Neither the Builder orders nor their dates survive.
use super::*;
use crate::economy::{actions::*, power};
use c6_core::{BuildingKind, DistrictKind, ProjectKind, ResourceKind};
use c6_rules::GovernorKind::Magnus;

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_harvest_lasers_and_power() {
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for minor_name in [CityState::Cardiff, CityState::HongKong] {
        let id = minor(&mut w, minor_name);
        w.add_envoys(A, id, 3);
    }
    let row = &pair["cities"][12];
    assert_eq!(row["plot"], 3131);
    let host = crate::lifecycle::apply_found_city(
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(3461),
        String::new(),
    );
    let biosphere = r.wonders.iter().find(|d| d.key == "biosphere").unwrap();
    assert!(
        pair["cities"][6]["wonders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["plot"] == 3291 && d["type"] == "BUILDING_BIOSPHERE")
    );
    w.complete_wonder(biosphere.kind, host, PlotId::new(3291));
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(3131),
        String::new(),
    );
    districts::complete(&mut w, city, row, DistrictKind::Spaceport, 3045);
    districts::complete(&mut w, city, row, DistrictKind::Harbor, 3298);
    for name in ["lighthouse", "shipyard", "seaport"] {
        assert_eq!(
            row["live_buildings"][format!("BUILDING_{}", name.to_ascii_uppercase())],
            3298
        );
        w.add_city_building(
            city,
            r.buildings.iter().find(|d| d.key == name).unwrap().kind,
        );
    }
    w.set_turn(218);
    let p = w.player_mut(A).unwrap();
    p.set_government(
        r.governments
            .iter()
            .find(|d| d.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    p.active_policies_mut().push(
        r.policies
            .iter()
            .find(|d| d.key == "integrated_space_cell")
            .unwrap()
            .kind,
    );
    p.space.space_stage = 4;
    p.set_governor_titles(2);
    let techs = num(&pair["turns"][217]["techs"]) as usize;
    assert_eq!(techs, 73);
    p.techs.insert(
        r.project(ProjectKind::TerrestrialLaser)
            .prereq_tech
            .unwrap()
            .index(),
    );
    for t in r.techs.iter().take(techs - 1) {
        p.techs.insert(t.kind.index());
    }
    assert_eq!(progress_percent(r, w.state(), A), 94);
    let launches = pair["lasers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l[1] == 3131)
        .collect::<Vec<_>>();
    assert_eq!(launches.len(), 8);
    assert!(
        launches
            .iter()
            .all(|l| l[2] == false && num(&l[0]) < num(&pair["future_tech"][0]))
    );
    let rate = num(&pair["project_rates"]["3131"][6]) - 2 * 12;
    assert_eq!(rate, 421);
    // Even six full regular credits at the upper edge of the report
    // interval and twelve unboosted removals fall short of eight orders.
    let mut regular = 0;
    for turn in 213..=218 {
        regular += num(&report(&pair, row)["Production"][turn.to_string()]) + 1;
    }
    assert_eq!(regular, 113);
    assert!((regular + 12 * 189) * rate < 8 * 600 * 256);
    let mut sites = vec![];
    for (n, end) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if end["oc"] != row["id"] {
            continue;
        }
        let start = &pair["start"]["plots"][n];
        let plot = PlotId::new(n as u32);
        let action = if start["f"] == "FEATURE_FOREST" && end["f"].is_null() {
            BuilderAction::RemoveFeature
        } else if start["r"] == "RESOURCE_STONE" && end["r"].is_null() {
            w.set_resource(plot, ResourceKind::Stone);
            BuilderAction::HarvestResource
        } else {
            continue;
        };
        w.transfer_territory(city, plot);
        let unit = crate::world::spawn_unit(&mut w, A, c6_core::UnitKind::Builder, plot, None);
        let plan = prepare_builder_action(r, w.state(), A, unit, action).unwrap();
        assert_eq!(plan.yields.production, 18900);
        sites.push((unit, action));
    }
    assert_eq!(sites.len(), 12);
    assert_eq!(
        sites
            .iter()
            .filter(|x| x.1 == BuilderAction::RemoveFeature)
            .count(),
        6
    );
    // A move destroys the governor object and its modifiers. This posting's
    // surviving effect serials precede even the first local launch.
    let magnus = &pair["governors"][3];
    assert_eq!(magnus["name"], "RESOURCE_MANAGER");
    assert_eq!(magnus["plot"], row["plot"]);
    assert_eq!(magnus["turns"], 5);
    for effect in [
        "GROUNDBREAKER_BONUS_HARVEST_YIELDS",
        "SURPLUS_LOGISTICS_EXTRA_GROWTH",
        "SURPLUS_LOGISTICS_TRADE_ROUTE_FOOD",
    ] {
        assert!(num(&magnus["effects"][effect]) < num(&launches[0][0]));
    }
    w.assign_governor(A, Magnus, city);
    w.promote_governor(A, c6_rules::GovernorPromotion::SurplusLogistics);
    let route_food = |w: &WorldMut<'_>| economy::trade::route_yields(r, w.state(), host, city).food;
    let food = route_food(&w);
    for _ in 0..4 {
        w.advance_governors(A);
    }
    assert_eq!(route_food(&w), food);
    for &(unit, action) in &sites {
        assert_eq!(
            prepare_builder_action(r, w.state(), A, unit, action)
                .unwrap()
                .yields
                .production,
            18900
        );
    }
    w.advance_governors(A);
    assert_eq!(route_food(&w), food + 200);
    // Supply the removals after establishment with no ordinary credits
    // or prior investment. Their dates and order are unknown.
    let item = ProductionItem::Project(ProjectKind::TerrestrialLaser);
    let baseline = w.state().players().get(A).unwrap().buildings_constructed;
    for (n, (unit, action)) in sites.into_iter().enumerate() {
        if w.state().cities().get(city).unwrap().queue.is_empty() {
            order(&mut w, city, item);
        }
        let plan = prepare_builder_action(r, w.state(), A, unit, action).unwrap();
        assert_eq!(plan.yields.production, 28300);
        let done = apply_builder_action(&mut w, A, plan);
        assert_eq!(done, (n % 3 != 0).then_some(item));
        let c = w.state().cities().get(city).unwrap();
        let overflow = i64::from(c.production_overflow) * 64 + i64::from(c.overflow_fraction);
        assert_eq!(
            overflow,
            if n % 3 == 1 {
                (283 * 421 - 317 * 256) * 25
            } else {
                0
            }
        );
    }
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.buildings_constructed - baseline, 8);
    assert_eq!(p.project_completions(ProjectKind::TerrestrialLaser), 8);
    let power = |w: &WorldMut<'_>| power::CityPower::current(r, w.state(), city).unwrap();
    assert_eq!((power(&w).free, power(&w).missing), (27, 13));
    for source in &pair["laser_sources"].as_array().unwrap()[1..] {
        let site = num(&source[3]);
        let plot = PlotId::new(site);
        let name = pair["end"]["plots"][site as usize]["im"].as_str().unwrap();
        let imp = r
            .improvements
            .iter()
            .find(|d| {
                d.key
                    .eq_ignore_ascii_case(name.trim_start_matches("IMPROVEMENT_"))
            })
            .unwrap();
        w.transfer_territory(city, plot);
        w.set_improvement(plot, imp.kind);
    }
    power::settle(&mut w, A);
    let current = power(&w);
    assert_eq!(
        pair["city_power"]["3131"],
        serde_json::json!([
            current.free * 256 / 3,
            current.temporary * 256,
            current.required * 256,
            8 * 5 * 256,
            current.last_power_notice
        ])
    );
    assert_eq!(
        (current.free, current.required, current.missing),
        (51, 40, 0)
    );
    assert_eq!(crate::progression::space::speed(r, w.state(), A), 8);
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_factory_shortage_at_824() {
    let pair = pair();
    let r = stock_rules();
    let row = &pair["cities"][9];
    assert_eq!(row["plot"], 824);
    let counts = &report(&pair, row)["BuildingsConstructed"];
    assert_eq!(counts["203"], 7);
    assert_eq!(counts["204"], 8);
    assert_eq!(row["building_keys"][7], "BUILDING_FACTORY");
    assert_eq!(counts["207"], 9);
    assert_eq!(row["building_keys"][8], "BUILDING_COAL_POWER_PLANT");
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(824),
        String::new(),
    );
    let zone = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(DistrictKind::IndustrialZone);
    districts::complete(&mut w, city, row, zone, 992);
    districts::complete(&mut w, city, row, DistrictKind::Campus, 1077);
    w.add_city_building(city, BuildingKind::ResearchLab);
    // Supply two of the final three solar farms and no other power.
    for q in [826, 742] {
        assert_eq!(pair["end"]["plots"][q]["im"], "IMPROVEMENT_SOLAR_FARM");
        let plot = PlotId::new(q as u32);
        w.transfer_territory(city, plot);
        w.set_improvement(
            plot,
            r.improvements
                .iter()
                .find(|d| d.key == "solar_farm")
                .unwrap()
                .kind,
        );
    }
    let mut events = vec![];
    for turn in 202..=216 {
        w.set_turn(turn);
        if turn == 203 {
            w.add_city_building(city, BuildingKind::Factory);
        }
        if turn == 206 {
            w.add_city_building(city, BuildingKind::CoalPowerPlant);
        }
        w.player_mut(A).unwrap().strategic_stock[ResourceKind::Coal.index()] = 1;
        power::dispatch(&mut w, A, None);
        events.extend(
            w.runtime_mut()
                .take_notices()
                .into_iter()
                .filter(|e| matches!(e, crate::Notice::CityUnpowered { .. }))
                .map(|e| (turn, e)),
        );
    }
    assert_eq!(
        events,
        [(
            203,
            crate::Notice::CityUnpowered {
                city,
                required: 5,
                supplied: 4
            }
        )]
    );
    assert_eq!(
        pair["city_power"]["824"][4],
        w.state().cities().get(city).unwrap().last_power_notice
    );
}
