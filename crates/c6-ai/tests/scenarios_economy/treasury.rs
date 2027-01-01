use super::*;
use c6_core::UnitKind;

#[test]
fn deficits_apply_amenity_loss_and_disband_unpromoted_paid_units_first() {
    let (sim, (city, free, veteran, rookie)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 16);
        let free = spawn(w, A, UnitKind::Warrior, 4);
        let veteran = spawn(w, A, UnitKind::Knight, 5);
        w.grant_unit_promotion(veteran, 0);
        let rookie = spawn(w, A, UnitKind::Swordsman, 6);
        (city, free, veteran, rookie)
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let base = economy::city_net_amenities(w.state(), city);
    for (net, loss) in [(-900, 1), (-901, 2), (100, 0)] {
        economy::treasury::settle(&mut w, A, net, 0);
        assert_eq!(economy::city_net_amenities(w.state(), city), base - loss);
        assert!(w.state().units().get(free).is_some() && w.state().units().get(veteran).is_some());
        assert_eq!(w.state().units().get(rookie).is_none(), net != -900);
    }
    assert_eq!(s.players().get(A).unwrap().gold, 100);
}

#[test]
fn operating_costs_and_category_reports_diverge_on_damage() {
    use c6_core::{BuildingKind::Library, DistrictKind::Campus};
    use c6_sim::{economy::treasury::gold_budget, state::ProductionItem};

    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 16);
        let base = gold_budget(w.state(), A);
        let district = i64::from(w.rules().district(Campus).maintenance) * 100;
        let building = i64::from(w.rules().building(Library).maintenance) * 100;
        assert!(district > 0 && building > 0);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: Campus,
                plot: plot(4),
            },
        );
        let site = w.board().district(plot(4)).unwrap();
        w.add_city_building(city, Library);
        let intact = gold_budget(w.state(), A);
        assert_eq!(intact.districts, base.districts + district);
        assert_eq!(intact.buildings, base.buildings + building);
        w.pillage_building(city, Library);
        w.set_district_pillaged(site, true);
        let damaged = gold_budget(w.state(), A);
        assert_eq!(damaged.districts, base.districts);
        assert_eq!(damaged.buildings, base.buildings);
        assert_eq!(damaged.reported_districts, base.reported_districts);
        assert_eq!(
            damaged.reported_buildings,
            base.reported_buildings + building
        );
    });
}
