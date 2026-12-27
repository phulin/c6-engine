//! A late-game production step on the two original capitals.
use super::*;

#[test]
fn station_completion_changes_dispatch_after_this_turns_travel_and_replays() {
    let (r, i) = stock_rules();
    let mut seed = duel();
    let home = capital(&seed, CHINA);
    let mut log = DeltaLog::new();
    let mut w = seed.world_mut(&mut log);
    district(&mut w, home, i.spaceport);
    district(&mut w, home, i.industrial_zone);
    district(&mut w, home, i.campus);
    for k in [
        i.library,
        i.university,
        i.research_lab,
        i.workshop,
        i.factory,
        i.coal_plant,
    ] {
        w.add_city_building(home, k);
    }
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_gold(100000);
    p.set_current_tech(Some(i.rocketry));
    p.space_mut().space_stage = 3;
    p.strategic_stock_mut()[i.aluminum.index()] = 30;
    for k in [i.exoplanet, i.terrestrial_laser] {
        p.insert_tech(r.project(k).prereq_tech.unwrap());
    }
    drop(p);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    for (k, fuel, opening, after, demand, missing) in [
        (i.exoplanet, 2, 0, 1, 5, 0),
        (i.lagrange_laser, 2, 1, 2, 5, 0),
        (i.terrestrial_laser, 2, 1, 1, 10, 2),
        (i.terrestrial_laser, 3, 1, 2, 10, 0),
    ] {
        let mut s = seed.clone();
        let mut w = s.world_mut(&mut log);
        if k != i.exoplanet {
            economy::complete_item(r, &mut w, &rt, home, Project(i.exoplanet));
        }
        w.player_mut(CHINA).unwrap().strategic_stock_mut()[i.coal.index()] = fuel;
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
            forecast.stock[i.aluminum.index()],
            if k == i.lagrange_laser { 0 } else { 30 }
        );
        economy::queue::place_order(
            r,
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
