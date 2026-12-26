use super::*;
use c6_core::{BuildingKind, Direction};
use c6_state::ProductionItem::{self, Building, District, RepairBuilding, Unit};

fn building(key: &str) -> BuildingKind {
    stock_rules()
        .0
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn eligible(sim: &Simulator, city: CityId, item: ProductionItem, expected: bool) {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    assert_eq!(
        view.producible_items(city).contains(&item),
        expected,
        "{item:?}"
    );
    assert_eq!(
        sim.validate(A, &Command::City(CityOrder::SetProduction { city, item }))
            .is_ok(),
        expected,
        "{item:?}"
    );
}
#[test]
fn water_mill_needs_a_river_at_the_center_and_feeds_local_grain_without_farms() {
    let (r, i) = stock_rules();
    for river in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_river(plot(if river { 3 } else { 4 }), Direction::East);
            let city = found(w, A, 3);
            found(w, B, 18);
            w.player_mut(A).unwrap().insert_tech(i.wheel);
            city
        });
        eligible(&sim, city, Building(i.water_mill), river);
    }
    for key in ["wheat", "rice", "maize", "cattle"] {
        let resource = r.resources.iter().find(|d| d.key == key).unwrap().kind;
        scenario(&[PlayerKind::Major; 2], |w| {
            w.set_river(plot(3), Direction::East);
            let city = found(w, A, 3);
            found(w, B, 18);
            for x in [4, 17] {
                w.set_resource(plot(x), resource);
            }
            let food = |w: &WorldMut<'_>, p, owner| {
                economy::plot_yields(r, w.state(), plot(p), Some(owner)).food
            };
            let base = food(w, 4, A);
            w.add_city_building(city, i.water_mill);
            assert_eq!(
                food(w, 4, A),
                base + if key == "cattle" { 0 } else { 100 },
                "{key}"
            );
            assert_eq!(food(w, 4, B), base);
            assert_eq!(food(w, 17, B), base);
            w.pillage_building(city, i.water_mill);
            assert_eq!(food(w, 4, A), base);
        });
    }
}

#[test]
fn monument_extra_culture_starts_at_full_loyalty_and_stops_on_pillage() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let culture = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), city).culture;
        let base = culture(w);
        w.add_city_building(city, i.monument);
        assert_eq!(culture(w), base + 200);
        w.edit_city(city, |c| c.set_loyalty_q8(100 * 256 - 1));
        assert_eq!(culture(w), base + 100);
        w.pillage_building(city, i.monument);
        assert_eq!(culture(w), base);
    });
}

#[test]
fn ordu_replaces_stable_in_both_exclusions_and_operating_prerequisites() {
    let (r, i) = stock_rules();
    let ordu = building("ordu");
    let armory = building("armory");
    for pillaged in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            let mut p = w.player_mut(A).unwrap();
            p.set_leader(Some(c6_rules::Leader::GenghisKhan));
            for t in &r.techs {
                p.insert_tech(t.kind);
            }
            economy::complete_item(
                r,
                w,
                &SimRuntime::rebuild(w.state()),
                city,
                District {
                    kind: i.encampment,
                    plot: plot(4),
                },
            );
            w.add_city_building(city, ordu);
            if pillaged {
                w.pillage_building(city, ordu);
            }
            city
        });
        eligible(&sim, city, Building(i.barracks), false);
        eligible(&sim, city, Building(armory), !pillaged);
    }
}

#[test]
fn enemy_combat_blocks_construction_and_repair_and_a_military_engineer_needs_a_working_armory() {
    let (r, i) = stock_rules();
    let armory = building("armory");
    for occupant in [None, Some(i.warrior), Some(i.builder)] {
        for status in 0..=2 {
            let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
                let city = found(w, A, 3);
                found(w, B, 18);
                for t in &r.techs {
                    w.player_mut(A).unwrap().insert_tech(t.kind);
                }
                economy::complete_item(
                    r,
                    w,
                    &SimRuntime::rebuild(w.state()),
                    city,
                    District {
                        kind: i.encampment,
                        plot: plot(4),
                    },
                );
                w.add_city_building(city, i.barracks);
                if status > 0 {
                    w.add_city_building(city, armory);
                }
                if status == 2 {
                    w.pillage_building(city, armory);
                }
                if let Some(unit) = occupant {
                    w.set_war(A, B, true);
                    spawn(w, B, unit, 4);
                }
                city
            });
            let open = occupant != Some(i.warrior);
            eligible(&sim, city, Building(armory), status == 0 && open);
            eligible(&sim, city, RepairBuilding(armory), status == 2 && open);
            eligible(&sim, city, Unit(i.military_engineer), status == 1);
        }
    }
}
