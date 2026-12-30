use super::*;
use c6_core::UnitKind;
use c6_core::{BuildingKind, Direction, DistrictKind};
use c6_rules::{CityState, CityStateCategory, Leader};
use c6_sim::state::ProductionItem::{RepairBuilding, RepairDistrict};

fn building(key: &str) -> BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}

fn district(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind, x: u32) {
    economy::complete_item(
        w,
        city,
        District {
            kind,
            plot: plot(x),
        },
    );
}

fn trained(w: &mut WorldMut<'_>, buildings: &[BuildingKind]) {
    w.edit_player_facts(A, |p| {
        for &k in buildings {
            let b = stock_rules().building(k);
            if let Some(t) = b.prereq_tech {
                p.techs.insert(t.index());
            }
            if let Some(c) = b.prereq_civic {
                p.civics.insert(c.index());
            }
        }
    })
}

#[test]
fn pearl_of_the_danube_uses_the_shared_river_edge_and_remembers_an_unfunded_site() {
    let r = stock_rules();
    for (edge, expected) in [(Direction::East, 150), (Direction::West, 100)] {
        let (mut sim, city) = setup(|w, city| {
            w.set_river(plot(2), edge);
            w.edit_player_facts(A, |facts| facts.leader = Some(Leader::Matthias));
            trained(w, &[BuildingKind::Library]);
            district(w, city, DistrictKind::Campus, 3);
        });
        let item = Building(BuildingKind::Library);
        let turns = |s: &Simulator| {
            economy::production_turns(
                r,
                s.state(),
                s.state().cities().get(city).unwrap(),
                item,
                1000,
            )
        };
        assert_eq!(turns(&sim), Some(9));
        set(&mut sim, city, item);
        assert_eq!(
            sim.state()
                .cities()
                .get(city)
                .unwrap()
                .building_plot(BuildingKind::Library),
            Some(plot(3))
        );
        set(&mut sim, city, Train(UnitKind::Scout));
        credit(&mut sim, city, 100);
        assert_eq!(
            turns(&sim),
            Some(if edge == Direction::East { 6 } else { 9 })
        );
        set(&mut sim, city, item);
        credit(&mut sim, city, 100);
        assert_eq!(work(&sim, city), (expected, 0));
        // Complete with no unmodified overflow so the next repair starts from zero.
        assert_eq!(credit(&mut sim, city, 9000 - expected), Some(item));
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .pillage_building(city, BuildingKind::Library);
        let mut sim = Simulator::from_snapshot(state);
        set(&mut sim, city, RepairBuilding(BuildingKind::Library));
        credit(&mut sim, city, 100);
        assert_eq!(work(&sim, city), (expected, 0));
    }
}

#[test]
fn river_district_and_dutch_dam_repairs_use_their_own_zoning_plot() {
    let r = stock_rules();
    for (leader, role, expected) in [
        (Leader::Matthias, c6_rules::DistrictRole::Campus, 150),
        (Leader::Wilhelmina, c6_rules::DistrictRole::Dam, 150),
        (Leader::Wilhelmina, c6_rules::DistrictRole::Campus, 100),
    ] {
        let kind = r
            .districts
            .iter()
            .find(|d| d.role == role && !d.unique)
            .unwrap()
            .kind;
        let (mut sim, city) = setup(|w, city| {
            w.set_river(plot(2), Direction::East);
            w.edit_player_facts(A, |facts| facts.leader = Some(leader));
            w.edit_player_facts(A, |facts| {
                facts
                    .techs
                    .insert(r.district(kind).prereq_tech.unwrap().index())
            });
            district(w, city, kind, 3);
            let id = w.state().board().district(plot(3)).unwrap();
            w.edit_district(id, |d| d.pillaged = true);
        });
        let id = sim.state().board().district(plot(3)).unwrap();
        set(&mut sim, city, RepairDistrict(id));
        credit(&mut sim, city, 100);
        assert_eq!(work(&sim, city), (expected, 0));
    }
}

#[test]
fn dutch_harbor_claims_neighboring_land_and_the_barrier_is_faster_but_never_buyable() {
    let barrier = building("flood_barrier");
    let (mut sim, city) = setup(|w, city| {
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::Wilhelmina));
        w.set_terrain(plot(3), Terrain::Coast, false);
        w.set_lowland(plot(1), c6_sim::state::climate::Lowland::OneMeter);
        trained(w, &[barrier]);
        assert_eq!(w.state().board().owner(plot(4)), None);
        district(w, city, DistrictKind::Harbor, 3);
        assert_eq!(w.state().board().owner(plot(4)), Some(A));
    });
    let item = Building(barrier);
    assert_eq!(
        PlayerView::from_simulator(&sim, A).unwrap().purchase_cost(
            city,
            item,
            c6_sim::economy::Currency::Gold
        ),
        None
    );
    set(&mut sim, city, item);
    credit(&mut sim, city, 100);
    assert_eq!(work(&sim, city), (150, 0));
}

#[test]
fn english_industrial_building_and_military_engineer_bonuses_apply_to_both_leaders() {
    let workshop = building("workshop");
    let armory = building("armory");
    for leader in [Leader::Victoria, Leader::EleanorEngland] {
        let (mut sim, city) = setup(|w, city| {
            w.edit_player_facts(A, |facts| facts.leader = Some(leader));
            trained(w, &[workshop, armory]);
            district(w, city, DistrictKind::IndustrialZone, 3);
            district(w, city, DistrictKind::Encampment, 1);
            w.add_city_building(city, armory);
        });
        set(&mut sim, city, Building(workshop));
        credit(&mut sim, city, 100);
        assert_eq!(work(&sim, city), (119, 59));
        let item = Train(UnitKind::MilitaryEngineer);
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 8500), Some(item));
        let engineer = sim
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::MilitaryEngineer)
            .unwrap()
            .1;
        assert_eq!(engineer.charges, 4);
    }
}

#[test]
fn government_plaza_buildings_are_production_only() {
    let r = stock_rules();
    let hall = building("gov_wide");
    let (sim, city) = setup(|w, city| {
        district(w, city, r.building(hall).district, 3);
        w.edit_player(A, |p| {
            p.set_government(r.governments.iter().find(|g| g.tier == 1).unwrap().kind);
            p.set_gold(100000);
        });
    });
    let item = Building(hall);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.production_cost(city, item).is_some());
    assert_eq!(
        v.purchase_cost(city, item, c6_sim::economy::Currency::Gold),
        None
    );
    assert!(
        sim.validate(
            A,
            &Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item
            })
        )
        .is_err()
    );
}

#[test]
fn exclusive_building_replaces_placed_work_but_unplaced_tail_waits_for_validation() {
    let stable = building("stable");
    for purchase in [false, true] {
        let (mut sim, city) = setup(|w, city| {
            district(w, city, DistrictKind::Encampment, 3);
            trained(w, &[BuildingKind::Barracks, stable]);
            w.edit_player(A, |player| player.set_gold(100000));
        });
        set(&mut sim, city, Building(BuildingKind::Barracks));
        credit(&mut sim, city, 100);
        let item = Building(stable);
        if purchase {
            sim.execute(
                A,
                Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item,
                }),
            )
            .unwrap();
        } else {
            set(&mut sim, city, item);
            for next in [Building(BuildingKind::Barracks), Train(UnitKind::Scout)] {
                sim.execute(
                    A,
                    Command::City(CityOrder::Produce {
                        append: true,
                        city,
                        item: next,
                    }),
                )
                .unwrap();
            }
            assert_eq!(sim.state().cities().get(city).unwrap().queue.len(), 3);
            assert_eq!(credit(&mut sim, city, 12000), Some(item));
        }
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.building_plot(BuildingKind::Barracks), None);
        assert!(c.suspended.is_empty());
        assert!(c.has_building(stable));
        assert_eq!(
            c.active_order().map(|o| o.item),
            (!purchase).then_some(Train(UnitKind::Scout))
        );
    }
}

#[test]
fn forecast_uses_proposed_building_predicates_and_industrial_envoys_while_training() {
    let r = stock_rules();
    let (mut sim, city) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let city = found(w, A, 2);
            found(w, B, 10);
            found(w, C, 18);
            w.edit_player(C, |player| {
                player.city_state = CityState::ALL
                    .into_iter()
                    .find(|s| s.category() == CityStateCategory::Industrial)
            });
            w.set_met(A, C);
            w.add_envoys(A, C, 1);
            district(w, city, DistrictKind::Encampment, 3);
            trained(w, &[BuildingKind::Barracks]);
            w.edit_player(A, |player| {
                player.active_policies_mut().push(
                    r.policies
                        .iter()
                        .find(|p| p.key == "veterancy")
                        .unwrap()
                        .kind,
                )
            });
            city
        },
    );
    set(&mut sim, city, Train(UnitKind::Scout));
    let item = Building(BuildingKind::Barracks);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let forecast = v.production_turns(city, item);
    let yield_at_start = economy::production_yield(r, sim.state(), city, item);
    assert!(yield_at_start > v.city_yields(city).production);
    assert_eq!(
        economy::production_turns(r, sim.state(), v.own_city(city).unwrap(), item, 1000),
        Some(7)
    );
    set(&mut sim, city, item);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(yield_at_start, v.city_yields(city).production);
    assert_eq!(forecast, v.production_turns(city, item));
}

#[test]
fn workshop_of_the_world_requires_power_at_the_source_and_does_not_duplicate_regional_yields() {
    use c6_core::Yields;
    let r = stock_rules();
    let (sim, host) = setup(|w, city| {
        district(w, city, DistrictKind::IndustrialZone, 3);
        for key in [
            "factory",
            "airport",
            "food_market",
            "stock_exchange",
            "research_lab",
            "broadcast_center",
        ] {
            w.add_city_building(city, building(key));
        }
        // Match the capital's neutral happiness bracket so a regional
        // production delta is measured before any percentage penalties.
        let neighbor = found(w, A, 9);
        w.edit_city(neighbor, |c| c.luxury_amenities = 1);
        assert_eq!(economy::city_net_amenities(r, w.state(), neighbor), 0);
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let neighbor = w.state().players().get(A).unwrap().cities[1];
    let yields = |s: &GameState| [host, neighbor].map(|id| economy::city_yields(r, s, id));
    let compare = |w: &mut WorldMut<'_>, expected: [Yields; 2]| {
        w.edit_player_facts(A, |facts| facts.leader = None);
        let base = yields(w.state());
        for leader in [Leader::Victoria, Leader::EleanorEngland] {
            w.edit_player_facts(A, |facts| facts.leader = Some(leader));
            let y = yields(w.state());
            assert_eq!([y[0] - base[0], y[1] - base[1]], expected);
        }
    };
    compare(&mut w, [Yields::ZERO; 2]);
    w.edit_city(host, |c| c.power_supplied = 100);
    compare(
        &mut w,
        [
            Yields::whole(4, 8, 4, 4, 4, 0),
            Yields::whole(0, 4, 0, 0, 0, 0),
        ],
    );
    w.pillage_building(host, BuildingKind::Factory);
    w.pillage_building(host, building("research_lab"));
    compare(&mut w, [Yields::whole(4, 4, 4, 0, 4, 0), Yields::ZERO]);
}

#[test]
fn explicit_neighborhood_host_survives_reordering_but_purchases_use_first_district() {
    use c6_sim::state::ConstructionRequest;
    let r = stock_rules();
    let k = building("food_market");
    let d = r.building(k).district;
    for buy in [false, true] {
        let (mut sim, city) = setup(|w, city| {
            trained(w, &[k]);
            w.edit_player(A, |player| player.set_gold(500000));
            district(w, city, d, 1);
            district(w, city, d, 3);
        });
        let request = |x| ConstructionRequest::Building {
            kind: k,
            plot: plot(x),
        };
        let command = |x, append| {
            Command::City(CityOrder::Construct {
                city,
                request: request(x),
                append,
            })
        };
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.own_city(city)
                .and_then(|_| c6_sim::economy::construction_target(
                    sim.rules(),
                    sim.state(),
                    city,
                    request(3)
                )
                .ok()),
            Some(Building(k))
        );
        assert!(
            view.own_city(city)
                .and_then(|_| c6_sim::economy::construction_target(
                    sim.rules(),
                    sim.state(),
                    city,
                    request(2)
                )
                .ok())
                .is_none()
        );
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .own_city(city)
                .and_then(|_| c6_sim::economy::construction_target(
                    sim.rules(),
                    sim.state(),
                    city,
                    request(1)
                )
                .ok())
                .is_none()
        );
        set(&mut sim, city, Train(UnitKind::Scout));
        assert!(sim.execute(A, command(2, false)).is_err());
        sim.execute(A, command(3, true)).unwrap();
        assert_eq!(
            sim.state().cities().get(city).unwrap().building_plot(k),
            None
        );
        sim.execute(
            A,
            Command::City(CityOrder::MoveProduction {
                city,
                from: 1,
                to: 0,
            }),
        )
        .unwrap();
        assert_eq!(
            sim.state().cities().get(city).unwrap().building_plot(k),
            Some(plot(3))
        );
        credit(&mut sim, city, 1234);
        sim.execute(A, command(1, false)).unwrap();
        assert_eq!(work(&sim, city), (1234, 0));
        if buy {
            sim.execute(
                A,
                Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item: Building(k),
                }),
            )
            .unwrap();
        } else {
            assert_eq!(credit(&mut sim, city, 38000 - 1234), Some(Building(k)));
        }
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.has_building(k));
        assert_eq!(c.building_plot(k), Some(plot(if buy { 1 } else { 3 })));
        assert_eq!(c.active_order().unwrap().item, Train(UnitKind::Scout));
        assert!(c.construction_requests.is_empty());
        assert!(c.suspended.is_empty());
    }
}

#[test]
fn competing_neighborhood_builds_at_different_plots_use_separate_accounts() {
    use c6_sim::state::ConstructionRequest;
    let (market, mall) = (building("food_market"), building("shopping_mall"));
    let d = stock_rules().building(mall).district;
    let (mut sim, city) = setup(|w, city| {
        trained(w, &[market, mall]);
        district(w, city, d, 1);
        district(w, city, d, 3);
    });
    let command = |kind, x| {
        Command::City(CityOrder::Construct {
            city,
            request: ConstructionRequest::Building {
                kind,
                plot: plot(x),
            },
            append: false,
        })
    };
    sim.execute(A, command(market, 3)).unwrap();
    credit(&mut sim, city, 161);
    sim.execute(A, command(mall, 1)).unwrap();
    credit(&mut sim, city, 437);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.building_plot(market), Some(plot(3)));
    assert_eq!(c.building_plot(mall), Some(plot(1)));
    assert_eq!(c.suspended[0].progress, 161);
    sim.execute(A, command(market, 3)).unwrap();
    assert_eq!(work(&sim, city), (161, 0));
    assert_eq!(
        sim.state().cities().get(city).unwrap().suspended[0].progress,
        437
    );
}

#[test]
fn alternate_wonder_repair_is_one_owner_option_and_never_allows_a_qin_charge() {
    use c6_sim::state::ConstructionRequest;
    let r = stock_rules();
    let kind = c6_core::WonderKind::Pyramids;
    let (mut sim, (city, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::QinShiHuang));
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(c6_core::TechKind::Masonry.index())
        });
        for x in [1, 3] {
            w.set_terrain(plot(x), Terrain::Desert, false);
        }
        w.complete_wonder(kind, city, plot(1));
        w.set_wonder_pillaged(plot(1), true);
        (city, spawn(w, A, UnitKind::Builder, 3))
    });
    let request = ConstructionRequest::Wonder {
        kind,
        plot: Some(plot(3)),
    };
    let item = ProductionItem::Wonder {
        kind,
        plot: plot(1),
    };
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.own_city(city)
            .and_then(|_| c6_sim::economy::construction_target(
                sim.rules(),
                sim.state(),
                city,
                request
            )
            .ok()),
        Some(item)
    );
    sim.execute(
        A,
        Command::City(CityOrder::Construct {
            city,
            request,
            append: false,
        }),
    )
    .unwrap();
    assert!(sim.state().board().wonder_site(plot(3)).is_some());
    for credit_amount in [123, 21877] {
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.own_wonder_count(city), 1);
        assert_eq!(
            view.own_city(city)
                .into_iter()
                .flat_map(|c| c6_sim::economy::wonder_plots(
                    sim.rules(),
                    sim.state(),
                    c,
                    view.player(),
                    kind
                ))
                .collect::<Vec<_>>(),
            [plot(1)]
        );
        assert!(
            view.iter_producible_items(city)
                .collect::<Vec<_>>()
                .contains(&item)
        );
        assert!(
            !c6_sim::economy::district_charge::prepare_wonder(sim.rules(), sim.state(), A, builder)
                .is_some()
        );
        let other = PlayerView::from_simulator(&sim, B).unwrap();
        assert_eq!(other.own_wonder_count(city), 0);
        assert_eq!(
            other
                .own_city(city)
                .and_then(|_| c6_sim::economy::construction_target(
                    sim.rules(),
                    sim.state(),
                    city,
                    request
                )
                .ok()),
            None
        );
        assert!(
            other
                .own_city(city)
                .into_iter()
                .flat_map(|c| c6_sim::economy::wonder_plots(
                    sim.rules(),
                    sim.state(),
                    c,
                    other.player(),
                    kind
                ))
                .next()
                .is_none()
        );
        credit(&mut sim, city, credit_amount);
    }
    assert_eq!(sim.state().operating_wonder_city(kind), Some(city));
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.own_wonder_count(city), 1);
    assert!(
        view.own_city(city)
            .into_iter()
            .flat_map(|c| c6_sim::economy::wonder_plots(
                sim.rules(),
                sim.state(),
                c,
                view.player(),
                kind
            ))
            .next()
            .is_none()
    );
    assert_eq!(r.wonder(kind).cost, 220);
}
