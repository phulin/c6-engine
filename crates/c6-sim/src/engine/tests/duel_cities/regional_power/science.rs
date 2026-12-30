//! A late-game production step on the two original capitals.
use super::*;
use c6_core::{BuildingKind, DistrictKind, ProjectKind, ResourceKind};

#[test]
fn station_completion_changes_dispatch_after_this_turns_travel_and_replays() {
    let r = stock_rules();
    let mut seed = duel();
    let home = capital(&seed, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = seed.world_mut(&mut context);
    district(&mut w, home, DistrictKind::Spaceport);
    district(&mut w, home, DistrictKind::IndustrialZone);
    district(&mut w, home, DistrictKind::Campus);
    for k in [
        BuildingKind::Library,
        BuildingKind::University,
        BuildingKind::ResearchLab,
        BuildingKind::Workshop,
        BuildingKind::Factory,
        BuildingKind::CoalPowerPlant,
    ] {
        w.add_city_building(home, k);
    }
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_gold(100000);
    p.set_current_tech(Some(c6_core::TechKind::Rocketry));
    p.space_mut().space_stage = 3;
    p.strategic_stock_mut()[ResourceKind::Aluminum.index()] = 30;
    for k in [ProjectKind::Exoplanet, ProjectKind::TerrestrialLaser] {
        p.insert_tech(r.project(k).prereq_tech.unwrap());
    }
    drop(p);
    visibility::refresh_all(&mut w);
    for (k, fuel, opening, after, demand, missing) in [
        (ProjectKind::Exoplanet, 2, 0, 1, 5, 0),
        (ProjectKind::LagrangeLaser, 2, 1, 2, 5, 0),
        (ProjectKind::TerrestrialLaser, 2, 1, 1, 10, 2),
        (ProjectKind::TerrestrialLaser, 3, 1, 2, 10, 0),
    ] {
        let mut s = seed.clone();
        let mut w = s.world_mut(&mut context);
        if k != ProjectKind::Exoplanet {
            economy::complete_item(&mut w, home, Project(ProjectKind::Exoplanet));
        }
        w.player_mut(CHINA).unwrap().strategic_stock_mut()[ResourceKind::Coal.index()] = fuel;
        let item = Project(k);
        let cost = economy::city_production_cost_hundredths(
            r,
            w.state(),
            w.state().cities().get(home).unwrap(),
            item,
        );
        w.edit_city(home, |c| c.production_overflow = cost);
        let forecast = predict(w.state(), Some((home, item)));
        assert_eq!(
            (forecast.opening_expedition_speed, forecast.expedition_speed),
            (opening, after)
        );
        assert_eq!(
            (forecast.cities[0].required, forecast.cities[0].missing),
            (demand, missing)
        );
        assert_eq!(
            forecast.stock[ResourceKind::Aluminum.index()],
            if k == ProjectKind::LagrangeLaser {
                0
            } else {
                30
            }
        );
        economy::queue::place_order(
            &mut w,
            home,
            ProductionOrder {
                item,
                cost,
                progress: 0,
                fraction: 0,
            },
            false,
        );
        assert_eq!(forecast, predict(&s, None));
        let saved = serde_json::to_vec(&s).unwrap();
        let mut live = Simulator::from_snapshot(s).with_runtime_verification(true);
        let mut replay = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap())
            .with_runtime_verification(true);
        for sim in [&mut live, &mut replay] {
            sim.finish_activation(ROME, &mut Vec::new());
            let state = sim.state();
            let player = state.players().get(CHINA).unwrap();
            assert_eq!(player.space.expedition_distance, opening);
            assert_eq!(crate::progression::space::speed(r, state, CHINA), after);
            assert_eq!(player.power_fuel, forecast.fuel);
            assert_eq!(
                power::CityPower::current(r, state, home).unwrap(),
                forecast.cities[0]
            );
        }
        assert!(live.state() == replay.state());
    }
}
