use super::*;

#[test]
fn power_pools_fuel_regionally_after_upkeep_and_shortages_affect_strength() {
    use c6_sim::combat::evaluate_unit_strength;
    use c6_sim::state::ProductionItem::District;
    for (plant, fuel) in [
        (BuildingKind::CoalPowerPlant, ResourceKind::Coal),
        (BuildingKind::OilPowerPlant, ResourceKind::Oil),
        (BuildingKind::NuclearPowerPlant, ResourceKind::Uranium),
    ] {
        let (sim, (home, near, far, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let near = found(w, A, 8);
            let far = found(w, A, 14);
            found(w, B, 20);
            economy::complete_item(
                w,
                home,
                District {
                    kind: DistrictKind::IndustrialZone,
                    plot: plot(3),
                },
            );
            for city in [home, near, far] {
                w.add_city_building(city, BuildingKind::Factory);
            }
            w.add_city_building(home, plant);
            w.set_strategic_stock(A, ResourceKind::Oil, 1);
            w.change_resource_stock(A, fuel, 1);
            (home, near, far, spawn(w, A, UnitKind::Infantry, 2))
        });
        let mut state = sim.snapshot();
        let mut log = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut log);
        let strength = |s: &GameState| {
            evaluate_unit_strength(s, unit, true, AttackMode::Melee, None, plot(2), plot(3))
        };
        let base = strength(w.state());
        let unpowered = economy::city_yields(w.state(), home);
        economy::power::settle(&mut w, A);
        assert_eq!(strength(w.state()), base);
        assert_eq!(
            w.state().players().get(A).unwrap().strategic_amount(fuel),
            0
        );
        assert_eq!(
            economy::city_yields(w.state(), home).production,
            unpowered.production + 300
        );
        assert_eq!(w.state().cities().get(near).unwrap().power_supplied, 2);
        assert_eq!(w.state().cities().get(far).unwrap().power_supplied, 0);
        economy::power::settle(&mut w, A);
        assert_eq!(strength(w.state()), base - 20);
        assert_eq!(economy::city_yields(w.state(), home), unpowered);
    }
}

#[test]
fn fuel_penalties_use_whole_percent_then_q8_and_only_charge_serving_major_units() {
    let (sim, (army, minor)) = scenario(&[PlayerKind::Major, PlayerKind::CityState], |w| {
        let army = (1..=5)
            .map(|x| spawn(w, A, UnitKind::Infantry, x))
            .collect::<Vec<_>>();
        let minor = spawn(w, B, UnitKind::Infantry, 15);
        w.set_strategic_stock(A, ResourceKind::Oil, 4);
        w.set_strategic_stock(B, ResourceKind::Oil, 1);
        (army, minor)
    });
    let mut s = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    economy::power::settle(&mut w, B);
    assert_eq!(
        w.state()
            .players()
            .get(B)
            .unwrap()
            .strategic_amount(ResourceKind::Oil),
        1
    );
    assert_eq!(w.state().units().get(minor).unwrap().fuel_penalty, 0);
    economy::power::settle(&mut w, A);
    for &id in &army {
        assert_eq!(w.state().units().get(id).unwrap().fuel_penalty, 3);
    }
    let fresh = spawn(&mut w, A, UnitKind::Infantry, 6);
    assert_eq!(w.state().units().get(fresh).unwrap().fuel_penalty, 0);
    w.set_strategic_stock(A, ResourceKind::Oil, 6);
    economy::power::settle(&mut w, A);
    assert!(
        army.iter()
            .all(|&id| w.state().units().get(id).unwrap().fuel_penalty == 0)
    );
    assert!(
        !w.state()
            .players()
            .get(A)
            .unwrap()
            .shortages
            .contains(ResourceKind::Oil.index())
    );
}
