use super::*;
use c6_core::{BuildingKind, Direction};
use c6_core::{DistrictKind, ResourceKind, TechKind, UnitKind, WonderKind};
use c6_sim::state::ProductionItem::{self, Building, District, RepairBuilding, Unit};

fn building(key: &str) -> BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn eligible(sim: &Simulator, city: CityId, item: ProductionItem, expected: bool) {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    assert_eq!(
        view.iter_producible_items(city)
            .collect::<Vec<_>>()
            .contains(&item),
        expected,
        "{item:?}"
    );
    assert_eq!(
        sim.validate(
            A,
            &Command::City(CityOrder::Produce {
                append: false,
                city,
                item
            })
        )
        .is_ok(),
        expected,
        "{item:?}"
    );
}
#[test]
fn water_mill_needs_a_river_at_the_center_and_feeds_local_grain_without_farms() {
    let r = stock_rules();
    for river in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_river(plot(if river { 3 } else { 4 }), Direction::East);
            let city = found(w, A, 3);
            found(w, B, 18);
            w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Wheel.index()));
            city
        });
        eligible(&sim, city, Building(BuildingKind::WaterMill), river);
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
            w.add_city_building(city, BuildingKind::WaterMill);
            // The mill adjusts its city's plots for every observer.
            let local = base + if key == "cattle" { 0 } else { 100 };
            assert_eq!(food(w, 4, A), local, "{key}");
            assert_eq!(food(w, 4, B), local, "{key}");
            assert_eq!(food(w, 17, A), base);
            assert_eq!(food(w, 17, B), base);
            w.pillage_building(city, BuildingKind::WaterMill);
            assert_eq!(food(w, 4, A), base);
        });
    }
}

#[test]
fn monument_extra_culture_starts_at_full_loyalty_and_stops_on_pillage() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let culture = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), city).culture;
        let base = culture(w);
        w.add_city_building(city, BuildingKind::Monument);
        assert_eq!(culture(w), base + 200);
        w.edit_city(city, |c| c.set_loyalty_q8(100 * 256 - 1));
        assert_eq!(culture(w), base + 100);
        w.pillage_building(city, BuildingKind::Monument);
        assert_eq!(culture(w), base);
    });
}

#[test]
fn ordu_replaces_stable_in_both_exclusions_and_operating_prerequisites() {
    let r = stock_rules();
    let ordu = building("ordu");
    let armory = building("armory");
    for pillaged in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            w.edit_player_facts(A, |p| {
                p.leader = Some(c6_rules::Leader::GenghisKhan);
                for t in &r.techs {
                    p.techs.insert(t.kind.index());
                }
            });
            economy::complete_item(
                w,
                city,
                District {
                    kind: DistrictKind::Encampment,
                    plot: plot(4),
                },
            );
            w.add_city_building(city, ordu);
            if pillaged {
                w.pillage_building(city, ordu);
            }
            city
        });
        eligible(&sim, city, Building(BuildingKind::Barracks), false);
        eligible(&sim, city, Building(armory), !pillaged);
    }
}

#[test]
fn enemy_combat_blocks_construction_and_repair_and_a_military_engineer_needs_a_working_armory() {
    let r = stock_rules();
    let armory = building("armory");
    for occupant in [None, Some(UnitKind::Warrior), Some(UnitKind::Builder)] {
        for status in 0..=2 {
            let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
                let city = found(w, A, 3);
                found(w, B, 18);
                for t in &r.techs {
                    w.edit_player_facts(A, |facts| facts.techs.insert(t.kind.index()));
                }
                economy::complete_item(
                    w,
                    city,
                    District {
                        kind: DistrictKind::Encampment,
                        plot: plot(4),
                    },
                );
                w.add_city_building(city, BuildingKind::Barracks);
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
            let open = occupant != Some(UnitKind::Warrior);
            eligible(&sim, city, Building(armory), status == 0 && open);
            eligible(&sim, city, RepairBuilding(armory), status == 2 && open);
            eligible(&sim, city, Unit(UnitKind::MilitaryEngineer), status == 1);
        }
    }
}

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

#[test]
fn harbor_plot_bonuses_count_coast_not_ocean_and_housing_requires_a_coastal_center() {
    use c6_core::Yields;
    let r = stock_rules();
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
            w.add_city_building(city, BuildingKind::Lighthouse);
            assert_eq!(h(w) - housing, if coastal { 3 } else { 1 });
            w.add_city_building(city, port);
            w.add_city_building(city, BuildingKind::Shipyard);
            assert_eq!(y(w, plot(2)), ocean);
            assert_eq!(y(w, coast) - base, Yields::whole(1, 1, 2, 0, 0, 0));
            w.set_improvement(coast, c6_core::ImprovementKind::FishingBoats);
            let improved = y(w, coast);
            w.pillage_building(city, BuildingKind::Shipyard);
            assert_eq!(y(w, coast), improved);
            w.pillage_building(city, port);
            w.pillage_building(city, BuildingKind::Lighthouse);
            assert_eq!(improved - y(w, coast), Yields::whole(1, 0, 2, 0, 0, 0));
            assert_eq!(h(w), housing);
        });
    }
}

#[test]
fn lighthouse_restores_the_trade_slot_while_the_market_is_pillaged() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        let capacity = |w: &WorldMut<'_>| economy::trade::trade_capacity(r, w.state(), A);
        let before = capacity(w);
        w.add_city_building(city, BuildingKind::Lighthouse);
        assert_eq!(capacity(w), before + 1);
        w.add_city_building(city, BuildingKind::Market);
        assert_eq!(capacity(w), before + 1);
        w.pillage_building(city, BuildingKind::Market);
        assert_eq!(capacity(w), before + 1);
        w.pillage_building(city, BuildingKind::Lighthouse);
        assert_eq!(capacity(w), before);
        complete(w, city, RepairBuilding(BuildingKind::Lighthouse));
        assert_eq!(capacity(w), before + 1);
        complete(w, city, RepairBuilding(BuildingKind::Market));
        assert_eq!(capacity(w), before + 1);
        w.remove_city_building(city, BuildingKind::Market);
        assert_eq!(capacity(w), before + 1);
    });
}

#[test]
fn naval_training_stacks_only_for_operating_buildings_when_the_ship_is_created() {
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
                    kind: DistrictKind::Harbor,
                    plot: plot(4),
                },
            );
            for k in [BuildingKind::Lighthouse, BuildingKind::Shipyard, port] {
                w.add_city_building(city, k);
            }
            if damaged {
                w.pillage_building(city, port);
            }
            complete(w, city, Unit(UnitKind::Galley));
            complete(w, city, Unit(UnitKind::Warrior));
            w.pillage_building(city, BuildingKind::Lighthouse);
        });
        let saved: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        for (kind, xp) in [
            (UnitKind::Galley, if damaged { 50 } else { 75 }),
            (UnitKind::Warrior, 0),
        ] {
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
    let r = stock_rules();
    for (district, b, policy) in [
        (
            DistrictKind::Harbor,
            BuildingKind::Shipyard,
            "naval_infrastructure",
        ),
        (
            DistrictKind::IndustrialZone,
            BuildingKind::CoalPowerPlant,
            "craftsmen",
        ),
        (
            DistrictKind::Campus,
            building("madrasa"),
            "natural_philosophy",
        ),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            let nearby = found(w, A, 9);
            found(w, B, 18);
            if district == DistrictKind::Harbor {
                w.set_terrain(plot(4), Terrain::Coast, false);
            }
            if district == DistrictKind::Campus {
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
            if district == DistrictKind::IndustrialZone {
                w.claim_plot_for_city(city, plot(5));
                complete(
                    w,
                    city,
                    District {
                        kind: DistrictKind::Aqueduct,
                        plot: plot(5),
                    },
                );
            }
            let output = |w: &WorldMut<'_>, cid| {
                let y = economy::city_yields(r, w.state(), cid);
                if district == DistrictKind::Campus {
                    y.faith
                } else {
                    y.production
                }
            };
            let raw = economy::district_adjacency_yields(r, w.state(), district, plot(4));
            let source = raw.science + raw.gold + raw.production;
            assert!(source > 0);
            w.edit_player(A, |player| {
                player
                    .active_policies_mut()
                    .push(r.policies.iter().find(|p| p.key == policy).unwrap().kind)
            });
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
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let nearby = found(w, A, 9);
        found(w, B, 18);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::IndustrialZone,
                plot: plot(4),
            },
        );
        let factory = building("electronics_factory");
        w.add_city_building(city, factory);
        let culture = |w: &WorldMut<'_>, cid| economy::city_yields(r, w.state(), cid).culture;
        let home = culture(w, city);
        let other = culture(w, nearby);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(
                r.techs
                    .iter()
                    .find(|t| t.key == "electricity")
                    .unwrap()
                    .kind
                    .index(),
            )
        });
        assert_eq!(culture(w, city), home + 400);
        assert_eq!(culture(w, nearby), other);
        w.pillage_building(city, factory);
        assert_eq!(culture(w, city), home);
    });
}

fn tourism(w: &WorldMut<'_>) -> i32 {
    c6_sim::progression::culture::player_tourism_per_turn(stock_rules(), w.state(), A)
}

#[test]
fn entertainment_tourism_uses_host_population_and_operating_venues() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let before = tourism(w);
        let stadium = building("stadium");
        w.add_city_building(city, stadium);
        for (population, bonus) in [(9, 0), (10, 2), (19, 2), (20, 7)] {
            w.edit_city(city, |c| c.population = population);
            assert_eq!(tourism(w) - before, bonus);
        }
        w.pillage_building(city, stadium);
        assert_eq!(tourism(w), before);
        w.add_city_building(city, building("ferris_wheel"));
        assert_eq!(tourism(w) - before, 2);
    });
}

#[test]
fn aquatics_center_tourism_counts_local_completed_wonders_on_or_next_to_coast() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let other = found(w, A, 10);
        found(w, B, 18);
        for (x, kind) in [
            (1, WonderKind::Stonehenge),
            (4, WonderKind::Oracle),
            (5, WonderKind::Pyramids),
        ] {
            w.claim_plot_for_city(city, plot(x));
            w.complete_wonder(kind, city, plot(x));
        }
        w.set_terrain(plot(5), Terrain::Coast, false);
        let before = tourism(w);
        let center = building("aquatics_center");
        w.add_city_building(other, center);
        assert_eq!(tourism(w), before);
        w.add_city_building(city, center);
        assert_eq!(tourism(w), before + 4);
        w.pillage_building(city, center);
        assert_eq!(tourism(w), before);
    });
}

#[test]
fn thermal_bath_checks_owned_fissures_within_three_even_in_another_city() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let other = found(w, A, 8);
        found(w, B, 18);
        let bath = building("thermal_bath");
        let amenity = |w: &WorldMut<'_>, city| economy::city_net_amenities(r, w.state(), city);
        w.add_city_building(city, bath);
        let home = amenity(w, city);
        let nearby = amenity(w, other);
        let initial = tourism(w);
        w.set_feature(plot(7), c6_rules::Feature::GeothermalFissure);
        w.set_feature(plot(6), c6_rules::Feature::GeothermalFissure);
        assert_eq!(tourism(w), initial);
        w.claim_plot_for_city(other, plot(6));
        assert_eq!(amenity(w, city), home + 2);
        assert_eq!(amenity(w, other), nearby);
        assert_eq!(tourism(w), initial + 3);
        w.pillage_building(city, bath);
        assert_eq!(tourism(w), initial);
    });
}

#[test]
fn aquarium_and_stave_church_use_visible_resources_and_count_reef_separately() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let p = plot(4);
        w.set_terrain(p, Terrain::Coast, false);
        w.set_feature(p, c6_rules::Feature::Reef);
        w.set_resource(p, ResourceKind::Oil);
        let output = |w: &WorldMut<'_>| economy::plot_yields(r, w.state(), p, Some(A));
        let base = output(w);
        let aquarium = building("aquarium");
        let church = building("stave_church");
        w.add_city_building(city, aquarium);
        w.add_city_building(city, church);
        assert_eq!(output(w).science - base.science, 100);
        assert_eq!(output(w).production - base.production, 0);
        w.set_resource(p, ResourceKind::Fish);
        let active = output(w);
        w.pillage_building(city, aquarium);
        w.pillage_building(city, church);
        let bonus = active - output(w);
        assert_eq!((bonus.science, bonus.production), (200, 100));
    });
}

#[test]
fn zoo_science_and_stave_church_adjacency_stop_after_pillaging() {
    use c6_rules::Feature;
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let p = plot(4);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::HolySite,
                plot: p,
            },
        );
        w.set_feature(plot(5), Feature::Woods);
        let faith = |w: &WorldMut<'_>| {
            economy::district_adjacency_yields(r, w.state(), DistrictKind::HolySite, p).faith
        };
        let church = building("stave_church");
        let base = faith(w);
        w.add_city_building(city, church);
        assert_eq!(faith(w), base + 100);
        w.pillage_building(city, church);
        assert_eq!(faith(w), base);
        let zoo = building("zoo");
        for (feature, value) in [
            (Feature::Rainforest, 100),
            (Feature::Marsh, 100),
            (Feature::Woods, 0),
        ] {
            w.set_feature(plot(2), feature);
            let science =
                |w: &WorldMut<'_>| economy::plot_yields(r, w.state(), plot(2), Some(A)).science;
            let normal = science(w);
            w.add_city_building(city, zoo);
            assert_eq!(science(w), normal + value);
            w.pillage_building(city, zoo);
            assert_eq!(science(w), normal);
        }
    });
}

#[test]
fn trained_unit_xp_and_ordu_movement_follow_stock_ability_tags_and_survive_pillage() {
    let r = stock_rules();
    for (key, first, xp, extra) in [
        ("warrior", "barracks", 75, 0),
        ("lahore_nihang", "barracks", 75, 0),
        ("warrior_monk", "barracks", 0, 0),
        ("archer", "stable", 50, 0),
        ("scout", "barracks", 0, 0),
        ("catapult", "barracks", 50, 0),
        ("catapult", "ordu", 75, 0),
        ("horseman", "stable", 75, 0),
        ("horseman", "ordu", 75, 1),
        ("mongolian_keshig", "ordu", 25, 1),
        ("scythian_horse_archer", "ordu", 0, 0),
        ("sumerian_war_cart", "stable", 0, 0),
        ("biplane", "hangar", 75, 0),
    ] {
        let def = r.units.iter().find(|u| u.key == key).unwrap();
        let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            if def.tracks_religion() {
                let faith = crate::layers::religion(w, A, city);
                w.edit_city(city, |c| c.found_religion(faith));
            }
            if let Some(res) = def.prereq_resource {
                w.edit_player(A, |player| {
                    player.strategic_stock[res.index()] = i32::from(def.resource_cost)
                });
            }
            let sites = if first == "hangar" {
                vec![first, "airport"]
            } else {
                vec![first, "armory", "military_academy"]
            };
            for &site in &sites {
                w.add_city_building(city, building(site));
            }
            complete(w, city, Unit(def.kind));
            for &site in &sites {
                w.pillage_building(city, building(site));
            }
            w.state()
                .units()
                .iter()
                .find(|(_, u)| u.kind == def.kind)
                .unwrap()
                .0
        });
        let state: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let grants = state.unit_grants(id);
        assert_eq!(grants.training.xp_bonus(), xp, "{key}/{first}");
        assert_eq!(grants.training.movement(), extra, "{key}/{first}");
        if extra != 0 {
            assert_eq!(
                c6_sim::movement::max_movement(r, &state, id),
                MovementPoints::from_whole(u32::from(def.base_movement) + 1)
            );
        }
    }
}

#[path = "buildings/duel.rs"]
mod duel;
#[path = "buildings/formations.rs"]
mod formations;
#[path = "buildings/science.rs"]
mod science;

#[path = "buildings/plaza.rs"]
mod plaza;

#[test]
fn palace_inner_defense_follows_the_building_and_does_not_require_walls() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 3);
        let second = found(w, A, 9);
        found(w, B, 19);
        let strength = |w: &WorldMut<'_>, id| {
            c6_sim::combat::evaluate_city_defense(
                c6_sim::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                id,
            )
        };
        let base = strength(w, second);
        assert_eq!(strength(w, first), base + 3);
        w.remove_city_building(first, BuildingKind::Palace);
        w.add_city_building(second, BuildingKind::Palace);
        assert_eq!(strength(w, first), base);
        assert_eq!(strength(w, second), base + 3);
    });
}

#[test]
fn grand_bazaar_counts_each_local_improved_luxury_once_and_tracks_tile_swaps() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        let other = found(w, A, 10);
        found(w, B, 19);
        for (x, res) in [
            (4, ResourceKind::Silk),
            (6, ResourceKind::Silk),
            (7, ResourceKind::Diamonds),
        ] {
            w.claim_plot_for_city(city, plot(x));
            w.set_resource(plot(x), res);
            w.set_improvement(plot(x), r.resource(res).improvement);
        }
        let amenities = |w: &WorldMut<'_>| economy::city_net_amenities(r, w.state(), city);
        let base = amenities(w);
        let bazaar = building("grand_bazaar");
        w.add_city_building(city, bazaar);
        assert_eq!(amenities(w), base + 2);
        w.set_improvement_pillaged(plot(4), true);
        assert_eq!(amenities(w), base + 2);
        w.transfer_territory(other, plot(7));
        assert_eq!(amenities(w), base + 1);
        w.pillage_building(city, bazaar);
        assert_eq!(amenities(w), base);
        complete(w, city, RepairBuilding(bazaar));
        assert_eq!(amenities(w), base + 1);
    });
}

#[test]
fn grand_bazaar_adds_local_diversity_to_each_extracting_deposit() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        found(w, A, 12);
        found(w, B, 19);
        let bazaar = building("grand_bazaar");
        w.add_city_building(city, bazaar);
        for (x, res) in [
            (4, ResourceKind::Iron),
            (6, ResourceKind::Iron),
            (7, ResourceKind::Horses),
            (11, ResourceKind::Iron),
        ] {
            if x == 7 {
                w.claim_plot_for_city(city, plot(x));
            }
            w.set_resource(plot(x), res);
            w.set_improvement(plot(x), r.resource(res).improvement);
        }
        // Coal under the center is extracted, but it has no improvement
        // and therefore is not one of the improved resource types.
        w.set_resource(plot(5), ResourceKind::Coal);
        w.edit_player(A, |player| {
            player.revealed_resources.insert(ResourceKind::Iron.index())
        });
        w.edit_player(A, |player| {
            player.revealed_resources.insert(ResourceKind::Coal.index())
        });
        let collect = |w: &mut WorldMut<'_>| {
            w.edit_player(A, |player| player.strategic_stock.fill(0));
            economy::collect_strategic_resources(w, A);
            let p = w.state().players().get(A).unwrap();
            [ResourceKind::Iron, ResourceKind::Horses, ResourceKind::Coal]
                .map(|k| p.strategic_amount(k))
        };
        assert_eq!(collect(w), [8, 0, 4]);
        w.edit_player(A, |player| {
            player
                .revealed_resources
                .insert(ResourceKind::Horses.index())
        });
        assert_eq!(collect(w), [10, 4, 5]);
        w.set_improvement_pillaged(plot(7), true);
        assert_eq!(collect(w), [8, 0, 4]);
        w.pillage_building(city, bazaar);
        assert_eq!(collect(w), [6, 0, 3]);
    });
}

fn unlock(w: &mut WorldMut<'_>, owner: PlayerId, leader: c6_rules::Leader) {
    w.edit_player_facts(owner, |p| {
        p.leader = Some(leader);
    });
    for &u in &stock_rules().leader(Some(leader)).unwrap().unlocks {
        if let c6_rules::Unlock::Building(kind, _) = u {
            w.edit_player(owner, |p| {
                p.unique_buildings.insert(kind.index());
            });
        }
    }
}

#[test]
fn palgum_replaces_water_mill_requires_irrigation_and_a_river_and_feeds_local_fresh_water() {
    use c6_rules::Leader::*;
    let r = stock_rules();
    let palgum = building("palgum");
    for (leader, river, irrigation) in [
        (Hammurabi, false, true),
        (Hammurabi, true, false),
        (Hammurabi, true, true),
        (Joao, true, true),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            unlock(w, A, leader);
            if river {
                w.set_river(plot(3), Direction::East);
            }
            w.recompute_fresh_water();
            let city = found(w, A, 3);
            found(w, B, 18);
            w.edit_player_facts(A, |p| {
                p.techs.insert(TechKind::Wheel.index());
                if irrigation {
                    p.techs.insert(TechKind::Irrigation.index());
                }
            });
            city
        });
        eligible(
            &sim,
            city,
            Building(palgum),
            leader == Hammurabi && river && irrigation,
        );
        eligible(
            &sim,
            city,
            Building(BuildingKind::WaterMill),
            leader != Hammurabi && river,
        );
    }
    scenario(&[PlayerKind::Major; 2], |w| {
        unlock(w, A, Hammurabi);
        w.set_river(plot(3), Direction::East);
        w.set_river(plot(10), Direction::East);
        w.recompute_fresh_water();
        let city = found(w, A, 3);
        found(w, A, 10);
        found(w, B, 19);
        let food = |w: &WorldMut<'_>| {
            [3, 4, 2, 10].map(|x| economy::plot_yields(r, w.state(), plot(x), Some(A)).food)
        };
        let base = food(w);
        let housing = economy::city_housing(r, w.state(), city);
        let production = economy::city_yields(r, w.state(), city).production;
        complete(w, city, Building(palgum));
        assert_eq!(food(w), [base[0] + 100, base[1] + 100, base[2], base[3]]);
        assert_eq!(economy::city_housing(r, w.state(), city), housing + 1);
        assert_eq!(
            economy::city_yields(r, w.state(), city).production,
            production + 200
        );
        let p = w.state().players().get(A).unwrap();
        assert!(p.has_tech(TechKind::Construction));
        w.pillage_building(city, palgum);
        assert_eq!(food(w), base);
        complete(w, city, RepairBuilding(palgum));
        assert_eq!(food(w)[1], base[1] + 100);
    });
}

#[test]
fn navigation_school_requires_an_operating_library_and_replaces_university_for_labs() {
    use c6_rules::Leader::*;
    let r = stock_rules();
    let school = building("navigation_school");
    for leader in [Joao, Trajan] {
        for (education, library, pillaged) in [
            (true, false, false),
            (false, true, false),
            (true, true, true),
            (true, true, false),
        ] {
            let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
                unlock(w, A, leader);
                let city = found(w, A, 3);
                found(w, B, 18);
                complete(
                    w,
                    city,
                    District {
                        kind: DistrictKind::Campus,
                        plot: plot(4),
                    },
                );
                if library {
                    w.add_city_building(city, BuildingKind::Library);
                }
                if pillaged {
                    w.pillage_building(city, BuildingKind::Library);
                }
                if education {
                    w.edit_player_facts(A, |facts| {
                        facts
                            .techs
                            .insert(r.building(school).prereq_tech.unwrap().index())
                    });
                }
                city
            });
            let usable = education && library && !pillaged;
            eligible(&sim, city, Building(school), leader == Joao && usable);
            eligible(
                &sim,
                city,
                Building(BuildingKind::University),
                leader != Joao && usable,
            );
        }
    }
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        unlock(w, A, Joao);
        let city = found(w, A, 3);
        found(w, B, 18);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            },
        );
        w.add_city_building(city, BuildingKind::Library);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(
                r.building(BuildingKind::ResearchLab)
                    .prereq_tech
                    .unwrap()
                    .index(),
            )
        });
        assert!(
            economy::can_produce(r, w.state(), city, Building(BuildingKind::ResearchLab)).is_err()
        );
        complete(w, city, Building(school));
        city
    });
    eligible(&sim, city, Building(BuildingKind::ResearchLab), true);
    assert_eq!(r.building(school).concert_tourism, 500);
}

#[test]
fn navigation_school_counts_assigned_coast_pairs_and_operating_specialist_and_person_points() {
    use c6_rules::{GreatPersonClass as G, Leader};
    let r = stock_rules();
    let school = building("navigation_school");
    scenario(&[PlayerKind::Major; 2], |w| {
        unlock(w, A, Leader::Joao);
        let city = found(w, A, 5);
        let other = found(w, A, 10);
        found(w, B, 18);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            },
        );
        w.add_city_building(city, BuildingKind::Library);
        for x in [2, 6, 7, 8] {
            w.claim_plot_for_city(city, plot(x));
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.set_terrain(plot(3), Terrain::Ocean, false);
        w.claim_plot_for_city(city, plot(3));
        let science = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), city).science;
        let slots = |w: &WorldMut<'_>| {
            economy::citizens::managed_plots(r, w.state(), A, city)
                .unwrap()
                .iter()
                .find(|j| j.plot == plot(4))
                .unwrap()
                .capacity
        };
        let base = science(w);
        assert_eq!(slots(w), 1);
        w.add_city_building(city, school);
        assert_eq!(science(w), base + 600);
        assert_eq!(slots(w), 2);
        w.transfer_territory(other, plot(7));
        assert_eq!(science(w), base + 500);
        w.claim_plot_for_city(city, plot(1));
        w.set_terrain(plot(1), Terrain::Coast, false);
        assert_eq!(science(w), base + 500);
        let points = |w: &WorldMut<'_>| {
            [G::Scientist, G::Admiral]
                .map(|class| w.state().players().get(A).unwrap().person_points(class))
        };
        c6_sim::progression::great_people::settle_great_people(w, A);
        assert_eq!(points(w), [300, 100]);
        w.pillage_building(city, school);
        assert_eq!(science(w), base);
        assert_eq!(slots(w), 1);
        c6_sim::progression::great_people::settle_great_people(w, A);
        assert_eq!(points(w), [500, 100]);
    });
}

#[test]
fn navigation_school_boosts_only_local_naval_production_when_operating() {
    let r = stock_rules();
    let school = building("navigation_school");
    for (kind, pillaged, expected) in [
        (UnitKind::Galley, false, 1250),
        (UnitKind::Galley, true, 1000),
        (UnitKind::Warrior, false, 1000),
    ] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            unlock(w, A, c6_rules::Leader::Joao);
            w.set_terrain(plot(2), Terrain::Coast, false);
            let city = found(w, A, 3);
            found(w, B, 18);
            complete(
                w,
                city,
                District {
                    kind: DistrictKind::Campus,
                    plot: plot(4),
                },
            );
            w.add_city_building(city, BuildingKind::Library);
            w.add_city_building(city, school);
            if pillaged {
                w.pillage_building(city, school);
            }
            w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Sailing.index()));
            city
        });
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item: Unit(kind),
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        economy::credit_production(
            &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
            city,
            1000,
        );
        assert_eq!(
            state
                .cities()
                .get(city)
                .unwrap()
                .active_order()
                .unwrap()
                .progress,
            expected
        );
    }
}
