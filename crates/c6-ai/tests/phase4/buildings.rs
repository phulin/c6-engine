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

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(
        stock_rules().0,
        w,
        &SimRuntime::rebuild(w.state()),
        city,
        item,
    );
}

#[test]
fn harbor_plot_bonuses_count_coast_not_ocean_and_housing_requires_a_coastal_center() {
    use c6_core::Yields;
    let (r, i) = stock_rules();
    let port = building("seaport");
    for coastal in [false, true] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            let coast = plot(if coastal { 4 } else { 5 });
            w.claim_plot_for_city(city, coast);
            w.set_terrain(coast, Terrain::Coast, false);
            w.set_terrain(plot(2), Terrain::Ocean, false);
            let y = |w: &WorldMut<'_>, p| economy::plot_yields(r, w.state(), p, Some(A));
            let h = |w: &WorldMut<'_>| economy::city_housing(r, w.state(), city);
            let base = y(w, coast);
            let ocean = y(w, plot(2));
            let housing = h(w);
            w.add_city_building(city, i.lighthouse);
            assert_eq!(h(w) - housing, if coastal { 3 } else { 1 });
            w.add_city_building(city, port);
            w.add_city_building(city, i.shipyard);
            assert_eq!(y(w, plot(2)), ocean);
            assert_eq!(y(w, coast) - base, Yields::whole(1, 1, 2, 0, 0, 0));
            w.set_improvement(coast, i.fishing_boats);
            let improved = y(w, coast);
            w.pillage_building(city, i.shipyard);
            assert_eq!(y(w, coast), improved);
            w.pillage_building(city, port);
            w.pillage_building(city, i.lighthouse);
            assert_eq!(improved - y(w, coast), Yields::whole(1, 0, 2, 0, 0, 0));
            assert_eq!(h(w), housing);
        });
    }
}

#[test]
fn lighthouse_capacity_checks_market_presence_even_when_pillaged() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        let capacity = |w: &WorldMut<'_>| economy::trade::trade_capacity(r, w.state(), A);
        let before = capacity(w);
        w.add_city_building(city, i.lighthouse);
        assert_eq!(capacity(w), before + 1);
        w.add_city_building(city, i.market);
        assert_eq!(capacity(w), before + 1);
        w.pillage_building(city, i.market);
        assert_eq!(capacity(w), before);
        w.remove_city_building(city, i.market);
        assert_eq!(capacity(w), before + 1);
    });
}

#[test]
fn naval_training_stacks_only_for_operating_buildings_when_the_ship_is_created() {
    let (_, i) = stock_rules();
    let port = building("seaport");
    for damaged in [false, true] {
        let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 17);
            w.set_terrain(plot(4), Terrain::Coast, false);
            complete(
                w,
                city,
                District {
                    kind: i.harbor,
                    plot: plot(4),
                },
            );
            for k in [i.lighthouse, i.shipyard, port] {
                w.add_city_building(city, k);
            }
            if damaged {
                w.pillage_building(city, port);
            }
            complete(w, city, Unit(i.galley));
            complete(w, city, Unit(i.warrior));
            w.pillage_building(city, i.lighthouse);
        });
        let saved: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        for (kind, xp) in [(i.galley, if damaged { 50 } else { 75 }), (i.warrior, 0)] {
            let id = saved
                .units()
                .iter()
                .find(|(_, u)| u.kind == kind)
                .unwrap()
                .0;
            assert_eq!(saved.unit_grants(id).training.xp_bonus(), xp);
        }
    }
}

#[test]
fn district_copies_include_policy_modifiers_and_only_operate_in_the_host() {
    let (r, i) = stock_rules();
    for (district, b, policy) in [
        (i.harbor, i.shipyard, "naval_infrastructure"),
        (i.industrial_zone, i.coal_plant, "craftsmen"),
        (i.campus, building("madrasa"), "natural_philosophy"),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            let nearby = found(w, A, 9);
            found(w, B, 18);
            if district == i.harbor {
                w.set_terrain(plot(4), Terrain::Coast, false);
            }
            if district == i.campus {
                w.set_terrain(plot(5), Terrain::Mountain, false);
            }
            complete(
                w,
                city,
                District {
                    kind: district,
                    plot: plot(4),
                },
            );
            if district == i.industrial_zone {
                w.claim_plot_for_city(city, plot(5));
                complete(
                    w,
                    city,
                    District {
                        kind: i.aqueduct,
                        plot: plot(5),
                    },
                );
            }
            let output = |w: &WorldMut<'_>, cid| {
                let y = economy::city_yields(r, w.state(), cid);
                if district == i.campus {
                    y.faith
                } else {
                    y.production
                }
            };
            let raw = economy::district_adjacency_yields(r, w.state(), district, plot(4));
            let source = raw.science + raw.gold + raw.production;
            assert!(source > 0);
            w.player_mut(A)
                .unwrap()
                .active_policies_mut()
                .push(r.policies.iter().find(|p| p.key == policy).unwrap().kind);
            let before = output(w, city);
            let other = output(w, nearby);
            w.add_city_building(city, b);
            assert_eq!(output(w, city) - before, source * 2, "{policy}");
            assert_eq!(output(w, nearby), other);
            w.pillage_building(city, b);
            assert_eq!(output(w, city), before);
        });
    }
}

#[test]
fn electronics_factory_culture_uses_electricity_and_stays_local() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let nearby = found(w, A, 9);
        found(w, B, 18);
        complete(
            w,
            city,
            District {
                kind: i.industrial_zone,
                plot: plot(4),
            },
        );
        let factory = building("electronics_factory");
        w.add_city_building(city, factory);
        let culture = |w: &WorldMut<'_>, cid| economy::city_yields(r, w.state(), cid).culture;
        let home = culture(w, city);
        let other = culture(w, nearby);
        w.player_mut(A).unwrap().insert_tech(
            r.techs
                .iter()
                .find(|t| t.key == "electricity")
                .unwrap()
                .kind,
        );
        assert_eq!(culture(w, city), home + 400);
        assert_eq!(culture(w, nearby), other);
        w.pillage_building(city, factory);
        assert_eq!(culture(w, city), home);
    });
}
