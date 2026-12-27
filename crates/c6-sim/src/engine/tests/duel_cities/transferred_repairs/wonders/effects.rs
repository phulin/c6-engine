//! Distinguish effects attached to a player, a district or an improvement.
use super::*;
use c6_rules::{Terrain, UnitClass};

#[test]
fn torre_clears_paid_work_without_refund_and_activates_the_next_order_once() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let center = s.cities().get(city).unwrap().plot;
    let home = s.players().get(CHINA).unwrap().home_continent.unwrap();
    let site = ring(&s, city)[0];
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_continent(center, home + 1);
    w.set_terrain(site, Terrain::Coast, false);
    let item = Building(i.monument);
    let next = Unit(i.warrior);
    queue(&mut w, city, item, false);
    queue(&mut w, city, next, true);
    assert_eq!(invest(&mut w, city, 1100), None);
    let order = Wonder {
        kind: kind("torre_de_belem"),
        plot: site,
    };
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut log);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, &mut w, &rt, city, order);
    let s = reload(w.state());
    let c = s.cities().get(city).unwrap();
    assert!(c.has_operating_building(i.monument));
    assert_eq!(c.queue.len(), 1);
    assert_eq!(c.queue[0].item, next);
    assert!(!c.queue[0].has_progress());
    assert!(c.suspended.is_empty());
    assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
}

#[test]
fn aquatics_center_records_at_each_coastal_wonder_district_even_when_the_building_is_damaged() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let plots = ring(&s, city);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let pool = r
        .buildings
        .iter()
        .find(|b| b.key == "aquatics_center")
        .unwrap();
    let rt = SimRuntime::rebuild(w.state());
    let port = plots[2];
    w.set_terrain(port, Terrain::Coast, false);
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        District {
            kind: pool.district,
            plot: port,
        },
    );
    economy::complete_item(r, &mut w, &rt, city, Building(pool.kind));
    for (plot, k) in [(plots[0], i.oracle), (plots[1], i.pyramids)] {
        w.set_terrain(plot, Terrain::Coast, false);
        w.complete_wonder(k, city, plot);
    }
    economy::wonders::set_damage(r, &mut w, plots[1], true);
    culture::settle_tourism(r, &mut w, ROME);
    let at = |s: &GameState, p| {
        s.players()
            .get(ROME)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|row| row.plot == p)
            .map_or(0, |row| row.lifetime)
    };
    let mut s = reload(w.state());
    assert_eq!([plots[0], plots[1], port].map(|p| at(&s, p)), [4, 2, 0]);
    let mut w = s.world_mut(&mut log);
    w.pillage_building(city, pool.kind);
    economy::wonders::set_damage(r, &mut w, plots[1], false);
    culture::settle_tourism(r, &mut w, ROME);
    assert_eq!(
        [plots[0], plots[1], port].map(|p| at(w.state(), p)),
        [6, 4, 0]
    );
}

#[test]
fn arsenal_applies_to_naval_combat_tags_across_capture_and_damage() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let other = capital(&s, CHINA);
    let site = ring(&s, city)[0];
    let admiral = r.great_people_units[GreatPersonClass::Admiral as usize].unwrap();
    let ship = |class| r.units.iter().find(|u| u.class == class).unwrap().kind;
    let copies = |s: &GameState, id| {
        [
            i.galley,
            ship(UnitClass::NavalRanged),
            ship(UnitClass::NavalRaider),
            ship(UnitClass::NavalCarrier),
            admiral,
            i.archer,
        ]
        .map(|k| economy::trained_copies(r, s, id, k))
    };
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.complete_wonder(kind("venetian_arsenal"), city, site);
    let double = [2, 2, 2, 2, 1, 1];
    assert_eq!(copies(w.state(), city), double);
    assert_eq!(copies(w.state(), other), [1; 6]);
    w.set_war(ROME, CHINA, true);
    lifecycle::ownership::transfer(r, &mut w, city, CHINA, 100);
    let mut s = reload(w.state());
    assert_eq!(copies(&s, other), double);
    let mut w = s.world_mut(&mut log);
    economy::wonders::set_damage(r, &mut w, site, true);
    assert_eq!(copies(w.state(), other), [1; 6]);
    economy::wonders::set_damage(r, &mut w, site, false);
    assert_eq!(copies(w.state(), other), double);
}
