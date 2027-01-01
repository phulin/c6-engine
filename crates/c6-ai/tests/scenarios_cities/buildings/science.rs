use super::*;
use c6_core::{BeliefId, BuildingKind, DistrictKind, UnitKind};
use c6_rules::{GreatPersonClass, Leader};
use c6_sim::state::ProductionItem::{Project, RepairDistrict};

fn cards(w: &mut WorldMut<'_>, keys: &[&str]) {
    let r = stock_rules();
    w.set_active_policies(
        A,
        keys.iter()
            .map(|key| r.policies.iter().find(|p| p.key == *key).unwrap().kind)
            .collect(),
    );
}

#[test]
fn machu_picchu_uses_the_proposed_district_even_on_an_empty_site() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::Trajan));
        let city = found(w, A, 4);
        let host = found(w, A, 11);
        found(w, B, 18);
        let machu = r
            .wonders
            .iter()
            .find(|k| k.key == "machu_picchu")
            .unwrap()
            .kind;
        for x in [6, 12] {
            w.set_terrain(plot(x), Terrain::Mountain, false);
        }
        w.complete_wonder(machu, host, plot(12));
        city
    });
    let check = |sim: &Simulator, amount| {
        let v = PlayerView::from_simulator(sim, A).unwrap();
        let raw = |kind| v.district_site_yields(kind, plot(5)).unwrap();
        assert_eq!(raw(DistrictKind::IndustrialZone).production, amount);
        assert_eq!(raw(DistrictKind::CommercialHub).gold, amount);
        assert_eq!(raw(DistrictKind::TheaterSquare).culture, amount);
        assert_eq!(raw(DistrictKind::Campus).science, 100);
        assert_eq!(raw(DistrictKind::Campus).production, 0);
    };
    check(&sim, 100);
    let mut s = sim.snapshot();
    for damage in [true, false] {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_wonder_pillaged(plot(12), damage);
        check(
            &Simulator::from_snapshot(s.clone()),
            if damage { 0 } else { 100 },
        );
    }
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    complete(
        &mut w,
        city,
        District {
            kind: DistrictKind::IndustrialZone,
            plot: plot(5),
        },
    );
    let id = w.board().district(plot(5)).unwrap();
    let host = w.board().city_owner(plot(12)).unwrap();
    for (owner, expected) in [(B, 0), (A, 100)] {
        w.transfer_city(host, owner);
        assert_eq!(
            economy::district_output(w.state(), id).unwrap().production,
            expected
        );
    }
    let sim = Simulator::from_snapshot(s);
    check(&sim, 100);
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_district_yields(id)
            .unwrap()
            .production,
        100
    );
}

#[test]
fn collectivism_adds_to_five_year_plan_before_coal_copy_and_skips_work_ethic() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 4);
        found(w, B, 18);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::IndustrialZone,
                plot: plot(5),
            },
        );
        complete(
            w,
            city,
            District {
                kind: DistrictKind::HolySite,
                plot: plot(3),
            },
        );
        w.set_improvement(plot(6), c6_core::ImprovementKind::Quarry);
        w.set_terrain(plot(2), Terrain::Mountain, false);
        w.set_age(A, c6_rules::Age::Dark);
        let prophet = spawn(w, A, UnitKind::GreatProphet, 3);
        c6_sim::progression::religion::apply_found_religion(
            w,
            A,
            prophet,
            city,
            BeliefId::Tithe,
            BeliefId::WorkEthic,
        );
        let iz = w.state().board().district(plot(5)).unwrap();
        let holy = w.state().board().district(plot(3)).unwrap();
        let output = |w: &WorldMut<'_>, id| economy::district_output(w.state(), id).unwrap();
        let city_prod = |w: &WorldMut<'_>| economy::city_yields(w.state(), city).production;
        for (keys, production, faith) in [
            (&["collectivism"][..], 200, 100),
            (
                &["collectivism", "five_year_plan", "scripture"][..],
                300,
                200,
            ),
            (&["craftsmen", "collectivism"][..], 300, 100),
        ] {
            cards(w, keys);
            assert_eq!(output(w, iz).production, production);
            let mirror = output(w, holy);
            assert_eq!((mirror.faith, mirror.production), (faith, faith));
            let before = city_prod(w);
            assert_eq!(
                economy::building_output(w.state(), city, BuildingKind::CoalPowerPlant)
                    .unwrap()
                    .production,
                production
            );
            w.add_city_building(city, BuildingKind::CoalPowerPlant);
            assert_eq!(city_prod(w) - before, production);
            w.pillage_building(city, BuildingKind::CoalPowerPlant);
            assert_eq!(city_prod(w), before);
            w.set_district_pillaged(iz, true);
            assert_eq!(city_prod(w), before - production);
            complete(w, city, RepairDistrict(iz));
            complete(
                w,
                city,
                ProductionItem::RepairBuilding(BuildingKind::CoalPowerPlant),
            );
            assert_eq!(city_prod(w), before + production);
            w.remove_city_building(city, BuildingKind::CoalPowerPlant);
        }
    });
}

#[test]
fn royal_society_finishes_grants_with_damaged_lab_without_losing_remaining_specialists() {
    let r = stock_rules();
    let grants = Project(
        r.projects
            .iter()
            .find(|p| p.key == "campus_research_grants")
            .unwrap()
            .kind,
    );
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::QinShiHuang));
        let city = found(w, A, 4);
        let home = found(w, A, 11);
        found(w, B, 18);
        let society = building("gov_science");
        complete(
            w,
            home,
            District {
                kind: r.building(society).district,
                plot: plot(12),
            },
        );
        complete(w, home, Building(society));
        complete(
            w,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(5),
            },
        );
        for k in [
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::ResearchLab,
        ] {
            complete(w, city, Building(k));
        }
        w.set_city_population(city, 2);
        w.set_city_worked_plots(city, vec![plot(5); 2]);
        w.set_city_locked_plots(city, w.cities().get(city).unwrap().worked_plots.clone());
        w.pillage_building(city, BuildingKind::ResearchLab);
        economy::reassign_citizens(w, city);
        (city, spawn(w, A, UnitKind::Builder, 5))
    });
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item: grants,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_city_order_near_complete(city, 1);
    let saved = bincode::serialize(&state).unwrap();
    let mut live = Simulator::from_snapshot(state);
    let mut replay = Simulator::from_snapshot(bincode::deserialize(&saved).unwrap());
    for sim in [&mut live, &mut replay] {
        let v = PlayerView::from_simulator(sim, A).unwrap();
        let jobs = c6_sim::economy::citizens::managed_plots(sim.state(), A, city).unwrap();
        let job = jobs.iter().find(|j| j.plot == plot(5)).unwrap();
        assert_eq!((job.capacity, job.yields.science), (2, 300));
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.locked_plots, [plot(5); 2]);
        let price = c.queue[0].cost / 100;
        let charges = i32::from(sim.state().units().get(unit).unwrap().charges);
        let progress = v.game_progress_percent();
        let points =
            sim.state().players().get(A).unwrap().gp_points[GreatPersonClass::Scientist as usize];
        sim.execute(A, Command::Unit(UnitOrder::ProjectProduction { unit }))
            .unwrap();
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.used_project_charge && c.queue.is_empty());
        assert_eq!(
            c.project_yields_q8[c6_rules::ProjectYield::Science as usize],
            price * 256 * 2 * charges / 100 * 38 / 256
        );
        assert_eq!(
            sim.state().players().get(A).unwrap().gp_points[GreatPersonClass::Scientist as usize]
                - points,
            100 * (10 + 70 * progress / 100)
        );
    }
    assert!(live.state() == replay.state());
}
