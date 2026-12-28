use super::*;
use c6_rules::{DistrictRole, Feature, GovernorPromotion};
use c6_sim::progression::culture::player_tourism_per_turn;

#[test]
fn geothermal_plant_requires_a_fissure_and_gets_two_extra_power_from_reyna() {
    let (r, ids) = stock_rules();
    let plant = r
        .improvements
        .iter()
        .find(|d| d.key == "geothermal_plant")
        .unwrap();
    let building = |key: &str| r.buildings.iter().find(|b| b.key == key).unwrap().kind;
    let (mut sim, (city, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        let builder = spawn(w, A, ids.builder, 2);
        w.set_terrain(plot(2), Terrain::Grassland, true);
        w.set_feature(plot(2), Feature::GeothermalFissure);
        assert!(economy::can_build_improvement(r, w.state(), A, builder, plant.kind).is_err());
        w.player_mut(A)
            .unwrap()
            .insert_tech(plant.prereq_tech.unwrap());
        assert!(economy::can_build_improvement(r, w.state(), A, builder, ids.mine).is_err());
        let other = spawn(w, A, ids.builder, 4);
        assert!(economy::can_build_improvement(r, w.state(), A, other, plant.kind).is_err());
        for k in [
            ids.research_lab,
            building("broadcast_center"),
            building("stadium"),
        ] {
            w.add_city_building(city, k);
        }
        (city, builder)
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: plant.kind,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let read = |w: &mut WorldMut<'_>| {
        economy::power::settle(r, w, A);
        let y = economy::plot_yields(r, w.state(), plot(2), Some(A));
        (
            w.state().cities().get(city).unwrap().power_supplied,
            y.science,
            y.production,
        )
    };
    assert_eq!(read(&mut w), (4, 200, 300));
    let promo = GovernorPromotion::RenewableEnergy;
    let g = promo.governor();
    w.edit_governors(A, |governors, assigned| {
        assigned[g as usize] = city;
        governors.earned[g as usize] = promo.bit() | 1;
        governors.sites.push((g, city, g.turns_to_establish()));
    });
    assert_eq!(read(&mut w), (6, 200, 300));
    w.set_improvement_pillaged(plot(2), true);
    assert_eq!(read(&mut w), (0, 100, 100));
}

#[test]
fn geothermal_campus_aqueduct_and_thermal_bath_have_different_ownership_checks() {
    let (r, ids) = stock_rules();
    let bath = r
        .buildings
        .iter()
        .find(|d| d.key == "thermal_bath")
        .unwrap()
        .kind;
    let aqueduct = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Aqueduct)
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            District {
                kind: aqueduct,
                plot: plot(4),
            },
        );
        w.add_city_building(city, bath);
        let score = |s: &GameState| {
            (
                economy::city_net_amenities(r, s, city),
                player_tourism_per_turn(r, s, A),
            )
        };
        let (n, t) = score(w.state());
        w.set_feature(plot(5), Feature::GeothermalFissure);
        assert_eq!(w.state().board().owner(plot(5)), None);
        assert_eq!(score(w.state()), (n + 1, t));
        w.claim_plot_for_city(city, plot(6));
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), ids.campus, plot(6)).science,
            200
        );
        w.set_feature(plot(2), Feature::GeothermalFissure);
        assert_eq!(score(w.state()), (n + 3, t + 3));
        w.pillage_building(city, bath);
        assert_eq!(score(w.state()), (n - 1, t));
    });
}
