use super::*;
use c6_core::{Direction, DistrictKind, NaturalWonderKind, Yields};
use c6_core::{ImprovementKind, ResourceKind, WonderKind};
use c6_rules::{Feature, Leader};
use c6_sim::UnitOrder;
use c6_sim::state::ProductionItem::{self, Building, District, Wonder};

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

fn district(key: &str) -> DistrictKind {
    stock_rules()
        .districts
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

#[test]
fn city_founding_distinguishes_once_only_repeatable_and_discovery_conditions() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, B, 21);
        w.set_continent(plot(1), 1);
        w.set_continent(plot(5), 2);
        w.set_continent(plot(9), 2);
        w.set_terrain(plot(1), Terrain::Desert, true);
        w.set_terrain(plot(5), Terrain::Snow, false);
        w.set_terrain(plot(9), Terrain::Tundra, false);
        for x in [2, 6] {
            w.set_feature(plot(x), Feature::Volcano);
            w.discover_hazards(plot(x));
        }
        w.set_floodplain(plot(0), 1, 0);
        w.set_floodplain(plot(4), 2, 0);
        w.set_natural_wonder(plot(3), NaturalWonderKind::new(0));
        found(w, A, 1);
        assert_eq!(score(w.state(), A), 6);
        found(w, A, 5);
        assert_eq!(score(w.state(), A), 9);
        found(w, A, 9);
        assert_eq!(score(w.state(), A), 10);
        found(w, A, 13);
        assert_eq!(score(w.state(), A), 13);
        w.set_met(A, B);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(21).index());
        });
        found(w, A, 17);
        assert_eq!(score(w.state(), A), 14);
    });
    for (met, seen, x, expected) in [
        (false, true, 4, 0),
        (true, false, 4, 0),
        (true, true, 3, 0),
        (true, true, 4, 1),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            found(w, B, 9);
            if met {
                w.set_met(A, B);
            }
            if seen {
                w.update_player_sight(A, |p, _, _| {
                    p.discovered.insert(plot(9).index());
                });
            }
            found(w, A, x);
            assert_eq!(score(w.state(), A), expected);
        });
    }
}

#[test]
fn growth_milestones_ignore_minors_and_survive_regrowth_and_restore() {
    let (sim, (a, b)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let c = found(w, C, 12);
            let a = found(w, A, 3);
            let b = found(w, B, 20);
            for (id, owner, points) in [(c, C, 0), (a, A, 2)] {
                for (i, threshold) in [10, 15, 20, 25].into_iter().enumerate() {
                    w.edit_city(id, |city| city.population = threshold - 2);
                    assert!(economy::credit_food(w, id, 1000000));
                    assert_eq!(score(w.state(), owner), i as u32 * points);
                    assert!(economy::credit_food(w, id, 1000000));
                    assert_eq!(score(w.state(), owner), (i as u32 + 1) * points);
                }
            }
            (a, b)
        },
    );
    let mut state = Simulator::from_snapshot(sim.snapshot()).snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for id in [a, b] {
        w.edit_city(id, |city| city.population = 9);
        assert!(economy::credit_food(&mut w, id, 1000000));
    }
    assert_eq!(score(w.state(), A), 8);
    assert_eq!(score(w.state(), B), 1);
}

#[test]
fn raw_adjacency_checks_each_threshold_before_policy_scaling() {
    let r = stock_rules();
    for (kind, threshold) in [
        (DistrictKind::Campus, 3),
        (DistrictKind::HolySite, 3),
        (DistrictKind::TheaterSquare, 3),
        (DistrictKind::CommercialHub, 4),
        (DistrictKind::Harbor, 4),
        (DistrictKind::IndustrialZone, 4),
    ] {
        for high in [false, true] {
            scenario(&[PlayerKind::Major; 2], |w| {
                let city = found(w, A, 3);
                let n = plot(4);
                let mut adjacent = w
                    .state()
                    .board()
                    .geometry()
                    .neighbors_raw(n)
                    .into_iter()
                    .filter(|&p| p != plot(3));
                let [x, y, z] = std::array::from_fn(|_| adjacent.next().unwrap());
                for p in [x, y, z] {
                    w.claim_plot_for_city(city, p);
                }
                if kind == DistrictKind::Campus || kind == DistrictKind::HolySite {
                    for p in [x, y] {
                        w.set_terrain(p, Terrain::Mountain, false);
                    }
                    if high {
                        w.set_terrain(z, Terrain::Mountain, false);
                    }
                    let policy = r
                        .policies
                        .iter()
                        .find(|p| p.key == "natural_philosophy")
                        .unwrap();
                    w.player_mut(A)
                        .unwrap()
                        .active_policies_mut()
                        .push(policy.kind);
                } else if kind == DistrictKind::TheaterSquare {
                    w.complete_wonder(WonderKind::Pyramids, city, x);
                    if high {
                        complete(
                            w,
                            city,
                            District {
                                kind: DistrictKind::Encampment,
                                plot: y,
                            },
                        );
                    }
                } else if kind == DistrictKind::Harbor {
                    for p in [x, y].into_iter().take(if high { 2 } else { 1 }) {
                        w.set_terrain(p, Terrain::Ocean, false);
                        w.set_resource(p, ResourceKind::Fish);
                    }
                } else if kind == DistrictKind::CommercialHub {
                    if high {
                        w.set_river(n, Direction::East);
                    }
                    complete(
                        w,
                        city,
                        District {
                            kind: if high {
                                DistrictKind::Encampment
                            } else {
                                DistrictKind::Harbor
                            },
                            plot: x,
                        },
                    );
                    if high {
                        complete(
                            w,
                            city,
                            District {
                                kind: district("government"),
                                plot: y,
                            },
                        );
                    }
                } else {
                    complete(
                        w,
                        city,
                        District {
                            kind: DistrictKind::Aqueduct,
                            plot: x,
                        },
                    );
                    if high {
                        w.set_improvement(y, ImprovementKind::Quarry);
                    }
                }
                let before = score(w.state(), A);
                complete(w, city, District { kind, plot: n });
                let y = economy::district_adjacency_yields(r, w.state(), kind, n);
                assert_eq!(
                    y.total(),
                    (threshold - i32::from(!high)) * 100,
                    "{}",
                    r.district(kind).key
                );
                assert_eq!(
                    score(w.state(), A) - before,
                    if high { 3 } else { 0 },
                    "{}",
                    r.district(kind).key
                );
            });
        }
    }
}

#[test]
fn replacements_earn_unique_once_and_stack_only_the_dedication() {
    let r = stock_rules();
    let kind = district("seowon");
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 3);
        let two = found(w, A, 11);
        w.edit_age(A, |a| {
            a.dedications.insert(Dedication::Monumentality as usize);
        });
        {
            let p = w.player_facts_mut(A).unwrap();
            p.leader = Some(Leader::Seondeok);
            let p = w.player_mut(A).unwrap();
            p.unique_districts.insert(kind.index());
        }
        complete(
            w,
            one,
            District {
                kind,
                plot: plot(4),
            },
        );
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), kind, plot(4)).science,
            300
        );
        assert_eq!(score(w.state(), A), 5);
        complete(
            w,
            two,
            District {
                kind,
                plot: plot(12),
            },
        );
        assert_eq!(score(w.state(), A), 6);
        let foreign = found(w, B, 19);
        complete(
            w,
            foreign,
            District {
                kind,
                plot: plot(18),
            },
        );
        assert_eq!(score(w.state(), B), 0);
    });
    assert!(
        sim.state()
            .history()
            .contains(&(A, MomentKey::UniqueDistrict(kind)))
    );
    assert!(
        !sim.state()
            .history()
            .contains(&(A, MomentKey::HighAdjacency(kind)))
    );
    assert_ne!(kind, DistrictKind::Campus);
}

#[test]
fn full_district_accepts_replacement_and_world_first_awards_are_personal_afterward() {
    let r = stock_rules();
    let academy = r
        .buildings
        .iter()
        .find(|b| b.key == "military_academy")
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        for (owner, x, expected) in [(A, 3, 3), (B, 19, 2), (A, 11, 0)] {
            let city = found(w, owner, x);
            let before = score(w.state(), owner);
            complete(
                w,
                city,
                District {
                    kind: district("neighborhood"),
                    plot: plot(x + 1),
                },
            );
            assert_eq!(score(w.state(), owner) - before, expected);
            complete(
                w,
                city,
                District {
                    kind: district("ikanda"),
                    plot: plot(x - 1),
                },
            );
            complete(w, city, Building(academy));
            assert_eq!(
                score(w.state(), owner) - before,
                expected + if expected == 0 { 0 } else { 3 }
            );
            w.pillage_building(city, academy);
            let score_before = score(w.state(), owner);
            complete(w, city, ProductionItem::RepairBuilding(academy));
            assert_eq!(score(w.state(), owner), score_before);
        }
    });
}

#[test]
fn wonders_use_world_era_instead_of_the_owners_research() {
    for (era, score_for_wonder) in [(Ancient, 4), (Classical, 3)] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            w.set_world_era(era);
            complete(
                w,
                city,
                Wonder {
                    kind: WonderKind::Pyramids,
                    plot: plot(4),
                },
            );
            assert_eq!(score(w.state(), A), score_for_wonder);
        });
    }
}

#[test]
fn industrial_rows_round_separately_and_count_resources_only_when_revealed() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let target = plot(4);
        let [x, y, z] = {
            let mut a = w
                .state()
                .board()
                .geometry()
                .neighbors_raw(target)
                .into_iter()
                .filter(|&p| p != plot(3));
            std::array::from_fn(|_| a.next().unwrap())
        };
        for p in [x, y, z] {
            w.claim_plot_for_city(city, p);
        }
        w.set_improvement(x, ImprovementKind::Mine);
        w.set_improvement(y, ImprovementKind::LumberMill);
        w.set_resource(x, ResourceKind::Iron);
        let production = |w: &WorldMut<'_>| {
            economy::district_adjacency_yields(r, w.state(), DistrictKind::IndustrialZone, target)
                .production
        };
        assert_eq!(production(w), 0);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(c6_core::TechKind::BronzeWorking.index());
        assert_eq!(production(w), 100);
        w.set_improvement(z, ImprovementKind::Mine);
        assert_eq!(production(w), 200);
        w.set_improvement_pillaged(x, true);
        assert_eq!(production(w), 100);
        w.set_resource(z, ResourceKind::Wheat);
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), district("hansa"), target).production,
            200
        );
    });
}

#[test]
fn exclusion_rows_replace_half_adjacencies_including_odd_counts() {
    let r = stock_rules();
    for (leader, n) in [(None, 1), (Some(Leader::Pedro), 3), (Some(Leader::Hojo), 2)] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            w.player_facts_mut(A).unwrap().leader = leader;
            let target = plot(4);
            let mut a = w
                .state()
                .board()
                .geometry()
                .neighbors_raw(target)
                .into_iter()
                .filter(|&p| p != plot(3));
            for p in a.by_ref().take(3) {
                w.set_feature(p, Feature::Rainforest);
            }
            complete(
                w,
                city,
                District {
                    kind: DistrictKind::Campus,
                    plot: target,
                },
            );
            assert_eq!(
                economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, target)
                    .science,
                n * 100
            );
            assert_eq!(score(w.state(), A), if n >= 3 { 3 } else { 0 });
        });
    }
}

#[test]
fn disaster_fertility_and_first_renewable_energy_stack_once() {
    let r = stock_rules();
    let solar = r
        .improvements
        .iter()
        .find(|i| i.key == "solar_farm")
        .unwrap();
    let (mut sim, builders) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        if let Some(tech) = solar.prereq_tech {
            w.player_facts_mut(A).unwrap().techs.insert(tech.index());
        }
        if let Some(civic) = solar.prereq_civic {
            w.player_facts_mut(A).unwrap().civics.insert(civic.index());
        }
        [2, 4].map(|x| {
            w.add_fertility(plot(x), Yields::whole(1, 0, 0, 0, 0, 0));
            spawn(w, A, c6_core::UnitKind::Builder, x)
        })
    });
    let before = score(sim.state(), A);
    for builder in builders {
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: solar.kind,
            }),
        )
        .unwrap();
        assert_eq!(score(sim.state(), A) - before, 4);
        sim = Simulator::from_snapshot(sim.snapshot());
    }
}
