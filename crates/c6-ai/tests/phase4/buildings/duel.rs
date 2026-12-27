use super::*;
use PlayerKind::{CityState as Minor, Major};
use c6_rules::{CityState, Leader, great_people::actions::Legacy};

fn cards(w: &mut WorldMut<'_>, keys: &[&str]) {
    let r = stock_rules().0;
    *w.player_mut(A).unwrap().active_policies_mut() = keys
        .iter()
        .map(|&k| r.policies.iter().find(|p| p.key == k).unwrap().kind)
        .collect();
}

#[test]
fn maize_water_mill_adds_food_after_the_center_minimum_until_pillaged() {
    let (r, i) = stock_rules();
    let maize = r.resources.iter().find(|v| v.key == "maize").unwrap().kind;
    scenario(&[Major, Major], |w| {
        let center = plot(4);
        w.set_terrain(center, Terrain::Plains, false);
        w.set_resource(center, maize);
        w.set_river(center, Direction::East);
        w.player_mut(A).unwrap().set_leader(Some(Leader::Trajan));
        let home = found(w, A, 4);
        let tile = |w: &WorldMut<'_>| economy::plot_yields(r, w.state(), center, Some(A));
        let food = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), home).food;
        assert_eq!(
            (tile(w).food, tile(w).production, tile(w).gold),
            (200, 100, 200)
        );
        let baseline = food(w);
        assert!(economy::can_produce(r, w.state(), home, Building(i.water_mill)).is_err());
        w.player_mut(A).unwrap().insert_tech(i.wheel);
        economy::can_produce(r, w.state(), home, Building(i.water_mill)).unwrap();
        complete(w, home, Building(i.water_mill));
        assert_eq!(tile(w).food, 300);
        assert_eq!(food(w), baseline + 200);
        w.pillage_building(home, i.water_mill);
        assert_eq!(food(w), baseline);
        complete(w, home, RepairBuilding(i.water_mill));
        assert_eq!(food(w), baseline + 200);
    });
}

#[test]
fn doubled_adjacency_cannot_unlock_a_building_policy() {
    let (r, i) = stock_rules();
    for (kind, building, adjacency, policy) in [
        (i.campus, i.library, "natural_philosophy", "rationalism"),
        (
            i.theater_square,
            i.amphitheater,
            "aesthetics",
            "grand_opera",
        ),
        (i.commercial_hub, i.market, "town_charters", "free_market"),
    ] {
        let (sim, city) = scenario(&[Major, Major], |w| {
            w.player_mut(A)
                .unwrap()
                .set_leader(Some(Leader::QinShiHuang));
            let city = found(w, A, 4);
            found(w, B, 17);
            let site = plot(5);
            let district = District { kind, plot: site };
            let unlock = r.district(kind);
            assert!(economy::can_produce(r, w.state(), city, district).is_err());
            if let Some(t) = unlock.prereq_tech {
                w.player_mut(A).unwrap().insert_tech(t);
            }
            if let Some(c) = unlock.prereq_civic {
                w.player_mut(A).unwrap().insert_civic(c);
            }
            economy::can_produce(r, w.state(), city, district).unwrap();
            assert!(
                economy::can_produce(
                    r,
                    w.state(),
                    city,
                    District {
                        kind,
                        plot: plot(16)
                    }
                )
                .is_err()
            );
            assert!(economy::can_produce(r, w.state(), city, Building(building)).is_err());
            complete(w, city, district);
            economy::can_produce(r, w.state(), city, Building(building)).unwrap();
            complete(w, city, Building(building));
            let around = w.state().board().geometry().neighbors_raw(site);
            let mut vacant = around.into_iter().filter(|&p| p != plot(4));
            let a = vacant.next().unwrap();
            let b = vacant.next().unwrap();
            if kind == i.campus {
                w.set_terrain(a, Terrain::Mountain, false);
                w.set_terrain(b, Terrain::Mountain, false);
            } else if kind == i.theater_square {
                w.complete_wonder(i.oracle, city, a);
            } else {
                w.set_river(site, Direction::East);
            }
            let output = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), city);
            let base = output(w);
            cards(w, &[adjacency]);
            let doubled = output(w);
            assert_eq!(doubled - base, r.building(building).yields);
            cards(w, &[adjacency, policy]);
            assert_eq!(output(w), doubled, "{policy}");
            city
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.building_output(city, building),
            Some(r.building(building).yields)
        );
    }
}

#[test]
fn campus_scientists_and_power_scale_before_bologna_at_both_thresholds() {
    let (r, i) = stock_rules();
    for (population, supplied) in [(14, 0), (15, 3)] {
        let (sim, city) = scenario(&[Major, Major, Minor], |w| {
            let city = found(w, A, 4);
            found(w, B, 17);
            w.set_met(A, C);
            w.player_mut(C)
                .unwrap()
                .set_city_state(Some(CityState::Bologna));
            w.add_envoys(A, C, 6);
            let site = plot(5);
            complete(
                w,
                city,
                District {
                    kind: i.campus,
                    plot: site,
                },
            );
            let neighbors = w.state().board().geometry().neighbors_raw(site);
            for p in neighbors.into_iter().filter(|&p| p != plot(4)).take(4) {
                w.set_terrain(p, Terrain::Mountain, false);
            }
            for legacy in [
                Legacy::Libraries,
                Legacy::Universities,
                Legacy::Laboratories,
            ] {
                w.retire_person(A, legacy);
            }
            w.edit_city(city, |c| {
                c.population = population;
                c.luxury_amenities = 6;
                c.power_supplied = supplied;
            });
            cards(w, &["rationalism"]);
            let science = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), city).science;
            let base = science(w);
            for k in [i.library, i.university, i.research_lab] {
                w.add_city_building(city, k);
            }
            // Library 2+1, University 4+2, Lab 3+4 (+5 with power).
            // Bologna's building grants add 1+2+3 after the policy.
            let expected = if supplied == 0 {
                1600 * 3 / 2 + 600
            } else {
                2100 * 2 + 600
            };
            assert_eq!(science(w) - base, expected);
            w.pillage_building(city, i.library);
            assert_eq!(
                science(w) - base,
                expected - if population == 15 { 700 } else { 550 }
            );
            complete(w, city, RepairBuilding(i.library));
            assert_eq!(science(w) - base, expected);
            city
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let previews = [i.library, i.university, i.research_lab]
            .map(|k| view.building_output(city, k).unwrap().science);
        assert_eq!(
            previews,
            if supplied == 0 {
                [550, 1100, 1350]
            } else {
                [700, 1400, 2700]
            }
        );
        assert_eq!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .building_output(city, i.library),
            None
        );
    }
}

#[test]
fn mohenjo_daro_culture_follows_amphitheater_repair_and_unscaled_wonder_adjacency() {
    let (r, i) = stock_rules();
    let (sim, city) = scenario(&[Major, Major, Minor], |w| {
        let city = found(w, A, 4);
        found(w, B, 17);
        w.set_met(A, C);
        w.player_mut(C)
            .unwrap()
            .set_city_state(Some(CityState::MohenjoDaro));
        w.add_envoys(A, C, 1);
        let site = plot(5);
        complete(
            w,
            city,
            District {
                kind: i.theater_square,
                plot: site,
            },
        );
        let adj = w.state().board().geometry().neighbors_raw(site);
        let mut nearby = adj.into_iter().filter(|&p| p != plot(4));
        w.complete_wonder(i.oracle, city, nearby.next().unwrap());
        w.complete_wonder(i.pyramids, city, nearby.next().unwrap());
        cards(w, &["grand_opera"]);
        let culture = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), city).culture;
        let baseline = culture(w);
        w.add_city_building(city, i.amphitheater);
        assert_eq!(culture(w) - baseline, 400);
        w.pillage_building(city, i.amphitheater);
        let id = w.state().board().district(site).unwrap();
        w.edit_district(id, |d| d.pillaged = true);
        let repair = RepairBuilding(i.amphitheater);
        w.player_mut(A)
            .unwrap()
            .insert_civic(r.building(i.amphitheater).prereq_civic.unwrap());
        assert!(economy::can_produce(r, w.state(), city, repair).is_err());
        assert_eq!(culture(w), baseline - 400);
        complete(w, city, ProductionItem::RepairDistrict(id));
        assert_eq!(culture(w), baseline);
        economy::can_produce(r, w.state(), city, repair).unwrap();
        complete(w, city, repair);
        assert_eq!(culture(w) - baseline, 400);
        city
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.building_output(city, i.amphitheater).unwrap().culture,
        400
    );
}

#[test]
fn center_floor_precedes_adjacent_natural_wonder_and_drought() {
    let (r, _) = stock_rules();
    scenario(&[Major, Major], |w| {
        let p = plot(4);
        let city = found(w, A, 4);
        let center = |w: &WorldMut<'_>| economy::city_center_yields(r, w.state(), p, A);
        let production = center(w).production;
        let volcano = r
            .natural_wonders
            .iter()
            .position(|site| site.name == "Mount Vesuvius")
            .unwrap();
        w.set_natural_wonder(plot(5), c6_core::NaturalWonderKind::new(volcano as u16));
        assert_eq!(center(w).production, production + 100);
        let ring = w.state().board().geometry().neighbors_raw(p);
        w.edit_city(city, |c| c.worked_plots.clear());
        let before = economy::city_yields(r, w.state(), city);
        w.edit_climate(|climate| {
            let mut plots = [p; 7];
            plots[1..].copy_from_slice(&ring);
            climate
                .disasters
                .droughts
                .push(c6_state::disasters::Drought {
                    history: 0,
                    active: true,
                    plots,
                });
        });
        assert_eq!(center(w).food, 100);
        assert_eq!(
            economy::city_yields(r, w.state(), city).food,
            before.food - 100
        );
    });
}
