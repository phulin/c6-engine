//! Distinguish effects attached to a player, a district or an improvement.
use super::*;
use c6_core::{BuildingKind, UnitKind, WonderKind};
use c6_rules::{Terrain, UnitClass};

#[test]
fn torre_clears_paid_work_without_refund_and_activates_the_next_order_once() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let center = s.cities().get(city).unwrap().plot;
    let home = s.players().get(CHINA).unwrap().home_continent.unwrap();
    let site = ring(&s, city)[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_continent(center, home + 1);
    w.set_terrain(site, Terrain::Coast, false);
    let item = Building(BuildingKind::Monument);
    let next = Unit(UnitKind::Warrior);
    queue(&mut w, city, item, false);
    queue(&mut w, city, next, true);
    assert_eq!(invest(&mut w, city, 1100), None);
    let order = Wonder {
        kind: kind("torre_de_belem"),
        plot: site,
    };
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut context);
    economy::complete_item(&mut w, city, order);
    let s = reload(w.state());
    let c = s.cities().get(city).unwrap();
    assert!(c.has_operating_building(BuildingKind::Monument));
    assert_eq!(c.queue.len(), 1);
    assert_eq!(c.queue[0].item, next);
    assert!(!c.queue[0].has_progress());
    assert!(c.suspended.is_empty());
    assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
}

#[test]
fn aquatics_center_records_at_each_coastal_wonder_district_even_when_the_building_is_damaged() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let plots = ring(&s, city);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let pool = r
        .buildings
        .iter()
        .find(|b| b.key == "aquatics_center")
        .unwrap();
    let port = plots[2];
    w.set_terrain(port, Terrain::Coast, false);
    economy::complete_item(
        &mut w,
        city,
        District {
            kind: pool.district,
            plot: port,
        },
    );
    economy::complete_item(&mut w, city, Building(pool.kind));
    for (plot, k) in [
        (plots[0], WonderKind::Oracle),
        (plots[1], WonderKind::Pyramids),
    ] {
        w.set_terrain(plot, Terrain::Coast, false);
        w.complete_wonder(k, city, plot);
    }
    economy::wonders::set_damage(&mut w, plots[1], true);
    culture::settle_tourism(&mut w, ROME);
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
    let mut w = s.world_mut(&mut context);
    w.pillage_building(city, pool.kind);
    economy::wonders::set_damage(&mut w, plots[1], false);
    culture::settle_tourism(&mut w, ROME);
    assert_eq!(
        [plots[0], plots[1], port].map(|p| at(w.state(), p)),
        [6, 4, 0]
    );
}

#[test]
fn arsenal_applies_to_naval_combat_tags_across_capture_and_damage() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let other = capital(&s, CHINA);
    let site = ring(&s, city)[0];
    let admiral = r.great_people_units[GreatPersonClass::Admiral as usize].unwrap();
    let ship = |class| r.units.iter().find(|u| u.class == class).unwrap().kind;
    let copies = |s: &GameState, id| {
        [
            UnitKind::Galley,
            ship(UnitClass::NavalRanged),
            ship(UnitClass::NavalRaider),
            ship(UnitClass::NavalCarrier),
            admiral,
            UnitKind::Archer,
        ]
        .map(|k| economy::trained_copies(s, id, k))
    };
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.complete_wonder(kind("venetian_arsenal"), city, site);
    let double = [2, 2, 2, 2, 1, 1];
    assert_eq!(copies(w.state(), city), double);
    assert_eq!(copies(w.state(), other), [1; 6]);
    w.set_war(ROME, CHINA, true);
    lifecycle::ownership::transfer(&mut w, city, CHINA, 100);
    let mut s = reload(w.state());
    assert_eq!(copies(&s, other), double);
    let mut w = s.world_mut(&mut context);
    economy::wonders::set_damage(&mut w, site, true);
    assert_eq!(copies(w.state(), other), [1; 6]);
    economy::wonders::set_damage(&mut w, site, false);
    assert_eq!(copies(w.state(), other), double);
}

#[test]
fn lighthouse_moves_with_its_owner_and_only_modifies_the_embarked_base() {
    let mut s = duel();
    let city = capital(&s, ROME);
    let site = ring(&s, city)[0];
    let moves = |s: &GameState| {
        [ROME, CHINA].map(|owner| {
            // A support unit lacks every Lighthouse ability tag.
            let mut ram = crate::world::fresh_unit(s, owner, UnitKind::BatteringRam, site, None);
            [false, true].map(|embarked| {
                ram.embarked = embarked;
                crate::movement::base_moves(s, &ram)
            })
        })
    };
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.complete_wonder(kind("great_lighthouse"), city, site);
    assert_eq!(moves(w.state()), [[2, 3], [2, 2]]);
    lifecycle::ownership::transfer(&mut w, city, CHINA, 100);
    let mut s = reload(w.state());
    assert_eq!(moves(&s), [[2, 2], [2, 3]]);
    let mut w = s.world_mut(&mut context);
    economy::wonders::set_damage(&mut w, site, true);
    assert_eq!(moves(w.state()), [[2, 2]; 2]);
    economy::wonders::set_damage(&mut w, site, false);
    assert_eq!(moves(w.state()), [[2, 2], [2, 3]]);
}

#[test]
fn bridge_reinstalls_missing_roads_at_transfer_and_repair_but_keeps_better_routes() {
    use c6_core::{Direction, RouteTier};
    let mut s = duel();
    let city = capital(&s, ROME);
    let site = ring(&s, city)[0];
    let g = s.board().geometry();
    let east = g.neighbor(site, Direction::East).unwrap();
    let west = g.neighbor(site, Direction::West).unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let k = kind("golden_gate_bridge");
    w.set_terrain(site, Terrain::Coast, false);
    for p in [east, west] {
        w.set_terrain(p, Terrain::Plains, false);
        w.set_feature(p, c6_rules::Feature::None);
    }
    w.complete_wonder(k, city, site);
    economy::wonders::set_damage(&mut w, site, true);
    w.set_route(east, RouteTier::Railroad);
    w.set_route(west, RouteTier::None);
    w.set_cliff(site, Direction::East);
    w.set_cliff(site, Direction::West);
    lifecycle::ownership::transfer(&mut w, city, CHINA, 100);
    let b = w.state().board();
    assert!(b.wonder_pillaged(k));
    assert!(b.crosses_cliff(site, east));
    assert!(!b.crosses_cliff(site, west));
    assert_eq!(
        [east, site, west].map(|p| b.route(p)),
        [RouteTier::Railroad, RouteTier::Modern, RouteTier::Modern]
    );
    w.set_route_pillaged(east, true);
    w.set_route(west, RouteTier::Ancient);
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut context);
    economy::wonders::set_damage(&mut w, site, false);
    let b = w.state().board();
    assert_eq!(b.route_tier(east), RouteTier::Railroad);
    assert!(b.is_route_pillaged(east));
    assert_eq!(b.route(west), RouteTier::Modern);
}

#[test]
fn transferred_library_only_pays_for_foreign_scientists_while_operating() {
    use crate::progression::great_people::free_person;
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let capital = capital(w.state(), CHINA);
    let center = w.state().cities().get(capital).unwrap().plot;
    let b = w.state().board();
    let site = b
        .geometry()
        .neighborhood(center, 6)
        .find(|&p| {
            b.geometry().distance(center, p) >= 4
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && b.owner(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
        })
        .unwrap();
    let settler = spawn_unit(&mut w, CHINA, UnitKind::Settler, site, None);
    lifecycle::can_found_city(w.state(), CHINA, settler).unwrap();
    let host = lifecycle::apply_found_city(&mut w, CHINA, settler, site, String::new());
    let plot = ring(w.state(), host)[0];
    let item = Wonder {
        kind: kind("great_library"),
        plot,
    };
    economy::complete_item(&mut w, host, item);
    lifecycle::ownership::transfer(&mut w, host, ROME, 100);
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut context);
    let boosts = |s: &GameState| s.players().get(ROME).unwrap().tech_boosts.clone();
    let mut before = boosts(w.state());
    assert!(r.techs.iter().any(|t| t.era == c6_rules::Era::Ancient
        && t.has_boost
        && !before.contains(t.kind.index())));
    let class = GreatPersonClass::Scientist;
    // The owner's Scientist still triggers the normal Education Eureka.
    assert!(free_person(&mut w, ROME, class));
    before.insert(
        r.building(BuildingKind::University)
            .prereq_tech
            .unwrap()
            .index(),
    );
    assert_eq!(boosts(w.state()), before);
    economy::wonders::set_damage(&mut w, plot, true);
    assert!(free_person(&mut w, CHINA, class));
    assert_eq!(boosts(w.state()), before);
    economy::wonders::set_damage(&mut w, plot, false);
    assert_eq!(boosts(w.state()), before);
    assert!(free_person(&mut w, CHINA, class));
    let gained = boosts(w.state())
        .iter_ones()
        .filter(|&i| !before.contains(i))
        .map(|i| r.techs[i].era)
        .collect::<Vec<_>>();
    assert_eq!(gained, [c6_rules::Era::Ancient]);
}
