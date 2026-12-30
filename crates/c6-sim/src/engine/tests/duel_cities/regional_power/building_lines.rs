use super::*;
use c6_core::{BuildingKind, DistrictKind};
use c6_rules::Era;

fn neutral(w: &mut WorldMut<'_>, city: CityId) {
    let net = economy::city_net_amenities(stock_rules(), w.state(), city);
    w.set_city_luxury_amenities(
        city,
        w.cities().get(city).unwrap().luxury_amenities - net as i16,
    );
}

#[test]
fn worship_age_precedes_simultaneum_and_belongs_to_the_building_after_transfer() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = district(&mut w, city, DistrictKind::HolySite);
    let k = building("dar_e_mehr");
    w.set_world_era(Era::Classical);
    w.set_city_population(city, 15);
    neutral(&mut w, city);
    economy::create_building(&mut w, city, k);
    policy(&mut w, "simultaneum");
    // Damage to the district suppresses adjacency. The operating building
    // still receives the population-based half of the policy.
    w.set_district_pillaged(site, true);
    let faith = |s: &GameState| economy::city_yields(r, s, city).faith;
    let preview = |s: &GameState| economy::building_output(r, s, city, k).unwrap().faith;
    // Prince adds 8% for China after Simultaneum. 4.5 becomes
    // 1,244 Q8 ticks and 7.5 becomes 2,073. Rome has the same bonus without the policy.
    let start = faith(w.state());
    assert_eq!(preview(w.state()), 485);
    w.set_world_era(Era::Renaissance);
    assert_eq!(faith(w.state()) - start, 324);
    assert_eq!(preview(w.state()), 809);
    w.set_district_pillaged(site, false);
    w.transfer_city(city, ROME);
    neutral(&mut w, city);
    assert_eq!(preview(w.state()), 539);
    let old = faith(w.state());
    w.remove_city_building(city, k);
    assert!(old > faith(w.state()));
    assert_eq!(preview(w.state()), 323);
    economy::create_building(&mut w, city, k);
    assert_eq!(preview(w.state()), 323);
}

#[test]
fn preview_of_monument_checks_loyalty_before_purchase_and_repair() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let preview = |s: &GameState| {
        economy::building_output(r, s, city, BuildingKind::Monument)
            .unwrap()
            .culture
    };
    assert_eq!(preview(w.state()), 215);
    economy::create_building(&mut w, city, BuildingKind::Monument);
    w.pillage_building(city, BuildingKind::Monument);
    assert_eq!(preview(w.state()), 215);
    w.set_city_loyalty_q8(city, 100 * 256 - 1);
    assert_eq!(preview(w.state()), 107);
}

#[test]
fn camp_training_persists_but_capacity_and_housing_follow_operating_buildings() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let camp = district(&mut w, city, DistrictKind::Encampment);
    let armory = building("armory");
    let academy = building("military_academy");
    let status = |s: &GameState| {
        (
            economy::stockpile::capacity(r, s, s.players().get(CHINA).unwrap()),
            economy::city_housing(r, s, city),
        )
    };
    let (cap, housing) = status(w.state());
    for k in [BuildingKind::Barracks, armory, academy] {
        economy::create_building(&mut w, city, k);
    }
    assert_eq!(status(w.state()), (cap + 30, housing + 2));
    let unit = economy::grant_formation(
        &mut w,
        city,
        c6_core::UnitKind::Warrior,
        c6_rules::MilitaryFormation::Single,
    )
    .unwrap();
    w.pillage_building(city, academy);
    assert_eq!(status(w.state()), (cap + 20, housing + 1));
    economy::complete_item(&mut w, city, RepairBuilding(academy));
    assert_eq!(status(w.state()), (cap + 30, housing + 2));
    economy::district_loss::submerged(&mut w, camp);
    assert_eq!(status(w.state()), (cap, housing));
    assert_eq!(w.state().unit_grants(unit).training.xp_bonus(), 75);
}

mod ikanda;
