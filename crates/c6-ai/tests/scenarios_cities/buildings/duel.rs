use super::*;
use PlayerKind::{CityState as Minor, Major};
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind, WonderKind};
use c6_rules::{CityState, Leader, great_people::actions::Legacy};

fn cards(w: &mut WorldMut<'_>, keys: &[&str]) {
    let r = stock_rules();
    w.set_active_policies(
        A,
        keys.iter()
            .map(|&k| r.policies.iter().find(|p| p.key == k).unwrap().kind)
            .collect(),
    );
}

#[test]
fn maize_water_mill_adds_food_after_the_center_minimum_until_pillaged() {
    let r = stock_rules();
    let maize = r.resources.iter().find(|v| v.key == "maize").unwrap().kind;
    scenario(&[Major, Major], |w| {
        let center = plot(4);
        w.set_terrain(center, Terrain::Plains, false);
        w.set_resource(center, maize);
        w.set_river(center, Direction::East);
        w.set_leader(A, Some(Leader::Trajan));
        let home = found(w, A, 4);
        let tile = |w: &WorldMut<'_>| economy::plot_yields(w.state(), center, Some(A));
        let food = |w: &WorldMut<'_>| economy::city_yields(w.state(), home).food;
        assert_eq!(
            (tile(w).food, tile(w).production, tile(w).gold),
            (200, 100, 200)
        );
        let baseline = food(w);
        assert!(economy::can_produce(w.state(), home, Building(BuildingKind::WaterMill)).is_err());
        w.grant_tech(A, TechKind::Wheel);
        economy::can_produce(w.state(), home, Building(BuildingKind::WaterMill)).unwrap();
        complete(w, home, Building(BuildingKind::WaterMill));
        assert_eq!(tile(w).food, 300);
        assert_eq!(food(w), baseline + 200);
        w.pillage_building(home, BuildingKind::WaterMill);
        assert_eq!(food(w), baseline);
        complete(w, home, RepairBuilding(BuildingKind::WaterMill));
        assert_eq!(food(w), baseline + 200);
    });
}

#[test]
fn doubled_adjacency_cannot_unlock_a_building_policy() {
    let r = stock_rules();
    for (kind, building, adjacency, policy) in [
        (
            DistrictKind::Campus,
            BuildingKind::Library,
            "natural_philosophy",
            "rationalism",
        ),
        (
            DistrictKind::TheaterSquare,
            BuildingKind::Amphitheater,
            "aesthetics",
            "grand_opera",
        ),
        (
            DistrictKind::CommercialHub,
            BuildingKind::Market,
            "town_charters",
            "free_market",
        ),
    ] {
        let (sim, city) = scenario(&[Major, Major], |w| {
            w.set_leader(A, Some(Leader::QinShiHuang));
            let city = found(w, A, 4);
            found(w, B, 17);
            let site = plot(5);
            let district = District { kind, plot: site };
            let unlock = r.district(kind);
            assert!(economy::can_produce(w.state(), city, district).is_err());
            if let Some(t) = unlock.prereq_tech {
                w.grant_tech(A, t);
            }
            if let Some(c) = unlock.prereq_civic {
                w.grant_civic(A, c);
            }
            economy::can_produce(w.state(), city, district).unwrap();
            assert!(
                economy::can_produce(
                    w.state(),
                    city,
                    District {
                        kind,
                        plot: plot(16)
                    }
                )
                .is_err()
            );
            assert!(economy::can_produce(w.state(), city, Building(building)).is_err());
            complete(w, city, district);
            economy::can_produce(w.state(), city, Building(building)).unwrap();
            complete(w, city, Building(building));
            let around = w.state().board().geometry().neighbors_raw(site);
            let mut vacant = around.into_iter().filter(|&p| p != plot(4));
            let a = vacant.next().unwrap();
            let b = vacant.next().unwrap();
            if kind == DistrictKind::Campus {
                w.set_terrain(a, Terrain::Mountain, false);
                w.set_terrain(b, Terrain::Mountain, false);
            } else if kind == DistrictKind::TheaterSquare {
                w.complete_wonder(WonderKind::Oracle, city, a);
            } else {
                w.set_river(site, Direction::East);
            }
            let output = |w: &WorldMut<'_>| economy::city_yields(w.state(), city);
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
    for (population, supplied) in [(14, 0), (15, 3)] {
        let (sim, city) = scenario(&[Major, Major, Minor], |w| {
            let city = found(w, A, 4);
            found(w, B, 17);
            w.set_met(A, C);
            w.set_city_state_identity(C, Some(CityState::Bologna));
            w.add_envoys(A, C, 6);
            let site = plot(5);
            complete(
                w,
                city,
                District {
                    kind: DistrictKind::Campus,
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
                w.retire_person(A, legacy, None);
            }
            w.set_city_population(city, population);
            w.set_city_luxury_amenities(city, 6);
            w.set_city_power_supplied(city, supplied);
            cards(w, &["rationalism"]);
            let science = |w: &WorldMut<'_>| economy::city_yields(w.state(), city).science;
            let base = science(w);
            for k in [
                BuildingKind::Library,
                BuildingKind::University,
                BuildingKind::ResearchLab,
            ] {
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
            w.pillage_building(city, BuildingKind::Library);
            assert_eq!(
                science(w) - base,
                expected - if population == 15 { 700 } else { 550 }
            );
            complete(w, city, RepairBuilding(BuildingKind::Library));
            assert_eq!(science(w) - base, expected);
            city
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let previews = [
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::ResearchLab,
        ]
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
                .building_output(city, BuildingKind::Library),
            None
        );
    }
}

#[test]
fn mohenjo_daro_culture_follows_amphitheater_repair_and_unscaled_wonder_adjacency() {
    let r = stock_rules();
    let (sim, city) = scenario(&[Major, Major, Minor], |w| {
        let city = found(w, A, 4);
        found(w, B, 17);
        w.set_met(A, C);
        w.set_city_state_identity(C, Some(CityState::MohenjoDaro));
        w.add_envoys(A, C, 1);
        let site = plot(5);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::TheaterSquare,
                plot: site,
            },
        );
        let adj = w.state().board().geometry().neighbors_raw(site);
        let mut nearby = adj.into_iter().filter(|&p| p != plot(4));
        w.complete_wonder(WonderKind::Oracle, city, nearby.next().unwrap());
        w.complete_wonder(WonderKind::Pyramids, city, nearby.next().unwrap());
        cards(w, &["grand_opera"]);
        let culture = |w: &WorldMut<'_>| economy::city_yields(w.state(), city).culture;
        let baseline = culture(w);
        w.add_city_building(city, BuildingKind::Amphitheater);
        assert_eq!(culture(w) - baseline, 400);
        w.pillage_building(city, BuildingKind::Amphitheater);
        let id = w.state().board().district(site).unwrap();
        w.set_district_pillaged(id, true);
        let repair = RepairBuilding(BuildingKind::Amphitheater);
        w.grant_civic(
            A,
            r.building(BuildingKind::Amphitheater).prereq_civic.unwrap(),
        );
        assert!(economy::can_produce(w.state(), city, repair).is_err());
        assert_eq!(culture(w), baseline - 400);
        complete(w, city, ProductionItem::RepairDistrict(id));
        assert_eq!(culture(w), baseline);
        economy::can_produce(w.state(), city, repair).unwrap();
        complete(w, city, repair);
        assert_eq!(culture(w) - baseline, 400);
        city
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.building_output(city, BuildingKind::Amphitheater)
            .unwrap()
            .culture,
        400
    );
}

#[test]
fn center_floor_precedes_adjacent_natural_wonder_and_drought() {
    let r = stock_rules();
    scenario(&[Major, Major], |w| {
        let p = plot(4);
        let city = found(w, A, 4);
        let center = |w: &WorldMut<'_>| economy::city_center_yields(w.state(), p, A);
        let production = center(w).production;
        let volcano = r
            .natural_wonders
            .iter()
            .position(|site| site.name == "Mount Vesuvius")
            .unwrap();
        w.set_natural_wonder(plot(5), c6_core::NaturalWonderKind::new(volcano as u16));
        assert_eq!(center(w).production, production + 100);
        let ring = w.state().board().geometry().neighbors_raw(p);
        w.clear_city_workers(city);
        let before = economy::city_yields(w.state(), city);
        {
            let mut plots = [p; 7];
            plots[1..].copy_from_slice(&ring);
            w.add_drought_record(c6_sim::state::disasters::Drought {
                history: 0,
                active: true,
                plots,
            });
        };
        assert_eq!(center(w).food, 100);
        assert_eq!(
            economy::city_yields(w.state(), city).food,
            before.food - 100
        );
    });
}

#[test]
fn kilwa_applies_after_scientist_policy_and_envoy_grants_and_follows_the_order() {
    let r = stock_rules();
    let (sim, home) = scenario(&[Major, Major, Minor, Minor], |w| {
        let home = found(w, A, 3);
        found(w, B, 17);
        for (minor, kind) in [
            (C, CityState::Bologna),
            (PlayerId::new(3), CityState::Brussels),
        ] {
            w.set_met(A, minor);
            w.set_city_state_identity(minor, Some(kind));
            w.add_envoys(A, minor, 6);
        }
        complete(
            w,
            home,
            District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            },
        );
        w.complete_wonder(r.suzerainty_wonder.unwrap(), home, plot(2));
        w.retire_person(A, Legacy::Libraries, None);
        cards(w, &["rationalism"]);
        w.set_city_population(home, 15);
        w.set_city_luxury_amenities(home, 6);
        w.set_city_queue(
            home,
            vec![c6_sim::state::ProductionOrder {
                item: Building(BuildingKind::Monument),
                cost: 6000,
                progress: 0,
                fraction: 0,
            }],
        );
        home
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    // (2 + Hypatia) * 1.5 + Bologna, then Kilwa (+15%) on Q8 ticks.
    assert_eq!(
        v.building_output(home, BuildingKind::Library)
            .unwrap()
            .science,
        (1408 + 211) * 100 / 256
    );
    assert_eq!(
        v.building_output(home, BuildingKind::Factory)
            .unwrap()
            .production,
        575
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let base = economy::city_yields(w.state(), home);
    w.add_city_building(home, BuildingKind::Factory);
    assert_eq!(
        economy::city_yields(w.state(), home).production - base.production,
        575
    );
    w.set_city_order_item(home, 0, Unit(UnitKind::Warrior));
    assert_eq!(
        economy::building_output(w.state(), home, BuildingKind::Factory)
            .unwrap()
            .production,
        300
    );
}

#[test]
fn seeded_qin_dispatch_changes_next_opening_laboratory_after_mine_and_plant_damage() {
    use c6_sim::state::income::TICK;
    let r = stock_rules();
    let mut state = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let settler = w
        .state()
        .players()
        .get(B)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    let center = w.state().units().get(settler).unwrap().plot;
    let home = lifecycle::apply_found_city(&mut w, B, settler, center, String::new());
    let vacant: Vec<_> = w
        .state()
        .cities()
        .get(home)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|&p| {
            p != center
                && !w
                    .state()
                    .cities()
                    .get(home)
                    .unwrap()
                    .worked_plots
                    .contains(&p)
        })
        .collect();
    let mine = vacant[0];
    w.set_resource(mine, ResourceKind::Coal);
    w.set_improvement(mine, c6_core::ImprovementKind::Mine);
    w.grant_tech(B, r.resource(ResourceKind::Coal).reveal_tech.unwrap());
    for (kind, plot) in [
        (DistrictKind::Campus, vacant[1]),
        (DistrictKind::IndustrialZone, vacant[2]),
    ] {
        complete(&mut w, home, District { kind, plot });
    }
    for k in [
        BuildingKind::Library,
        BuildingKind::University,
        BuildingKind::ResearchLab,
        BuildingKind::Workshop,
        BuildingKind::Factory,
        BuildingKind::CoalPowerPlant,
    ] {
        w.add_city_building(home, k);
    }
    w.set_current_tech(B, Some(TechKind::Rocketry));
    w.set_current_civic(B, Some(c6_core::CivicKind::CodeOfLaws));
    w.set_city_queue(
        home,
        vec![c6_sim::state::ProductionOrder {
            item: Unit(UnitKind::Builder),
            cost: 5000,
            progress: 0,
            fraction: 0,
        }],
    );
    let resume = |s: &GameState| {
        Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(s).unwrap()).unwrap())
    };
    let mut sim = resume(&state);
    for turn in 0..3 {
        if turn != 0 {
            for _ in 0..8 {
                let actor = sim.state().active_player();
                if actor == A {
                    break;
                }
                sim.execute(actor, Command::EndTurn).unwrap();
            }
            let mut state = sim.snapshot();
            let mut w = state.world_mut(&mut context);
            if turn == 1 {
                w.set_improvement_pillaged(mine, true);
                w.pillage_building(home, BuildingKind::CoalPowerPlant);
            } else {
                w.set_improvement_pillaged(mine, false);
                complete(&mut w, home, RepairBuilding(BuildingKind::CoalPowerPlant));
            }
            sim = resume(&state);
        }
        let v = PlayerView::from_simulator(&sim, B).unwrap();
        let p = v.player();
        let stock = p.strategic_amount(ResourceKind::Coal);
        let gain = v.strategic_accumulation()[ResourceKind::Coal.index()];
        assert_eq!(
            gain,
            if turn == 1 {
                0
            } else {
                r.resource(ResourceKind::Coal).extraction
            }
        );
        let expected = p.tech_progress_precise(TechKind::Rocketry.index())
            + v.income_and_production().0.science * TICK;
        let output = v
            .building_output(home, BuildingKind::ResearchLab)
            .unwrap()
            .science;
        assert_eq!(output > 500, turn == 1);
        sim.execute(A, Command::EndTurn).unwrap();
        sim = resume(sim.state());
        let p = sim.state().players().get(B).unwrap();
        assert_eq!(
            p.tech_progress_precise(TechKind::Rocketry.index()),
            expected
        );
        let spent = if turn == 1 { 0 } else { 2 };
        assert_eq!(p.strategic_amount(ResourceKind::Coal), stock + gain - spent);
        assert_eq!(
            sim.state().cities().get(home).unwrap().temporary_power(),
            if turn == 1 { 0 } else { 5 }
        );
    }
}

#[test]
fn commercial_and_harbor_specialists_keep_their_yield_row_when_the_last_slot_closes() {
    use c6_core::Yields;
    let stock = building("stock_exchange");
    let port = building("seaport");
    let (sim, city) = scenario(&[Major, Major], |w| {
        let city = found(w, A, 4);
        found(w, B, 17);
        w.set_terrain(plot(5), Terrain::Coast, false);
        for (kind, site) in [(DistrictKind::Harbor, 5), (DistrictKind::CommercialHub, 3)] {
            complete(
                w,
                city,
                District {
                    kind,
                    plot: plot(site),
                },
            );
        }
        for k in [
            BuildingKind::Market,
            BuildingKind::Bank,
            stock,
            BuildingKind::Lighthouse,
            BuildingKind::Shipyard,
            port,
        ] {
            w.add_city_building(city, k);
        }
        w.set_city_power_supplied(city, 3);
        city
    });
    let check = |sim: &Simulator, slots| {
        let v = PlayerView::from_simulator(sim, A).unwrap();
        let jobs = c6_sim::economy::citizens::managed_plots(sim.state(), A, city).unwrap();
        for (site, yield_row) in [
            (3, Yields::whole(0, 0, 6, 0, 0, 0)),
            (5, Yields::whole(2, 0, 2, 0, 0, 0)),
        ] {
            let job = jobs.iter().find(|p| p.plot == plot(site)).unwrap();
            assert_eq!((job.capacity, job.yields), (slots, yield_row));
        }
        assert_eq!(v.building_output(city, stock).unwrap().gold, 1100);
        assert_eq!(
            v.building_output(city, BuildingKind::Shipyard)
                .unwrap()
                .production,
            economy::district_output(sim.state(), sim.state().board().district(plot(5)).unwrap())
                .unwrap()
                .gold
        );
    };
    check(&sim, 3);
    let mut s = sim.snapshot();
    for k in [stock, port] {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .pillage_building(city, k);
    }
    check(&Simulator::from_snapshot(s), 2);
}

#[test]
fn oxford_and_ruhr_rates_follow_the_captured_city_without_granting_more_technologies() {
    use c6_rules::{Channel, TargetKind};
    use c6_sim::modifiers::Evaluation;
    let r = stock_rules();
    let (mut sim, (home, other, unit)) = scenario(&[Major, Major], |w| {
        let other = found(w, A, 2);
        found(w, B, 16);
        let city = found(w, B, 8);
        for (key, site) in [("oxford_university", 9), ("ruhr_valley", 7)] {
            let kind = r.wonders.iter().find(|d| d.key == key).unwrap().kind;
            complete(
                w,
                city,
                ProductionItem::Wonder {
                    kind,
                    plot: plot(site),
                },
            );
        }
        w.set_city_hp(city, 1);
        w.set_war(A, B, true);
        (city, other, spawn(w, A, UnitKind::Warrior, 7))
    });
    let rates = |s: &GameState, owner, city| {
        let y = Evaluation::for_city_as(s, owner, city)
            .sum_yields(TargetKind::City, Channel::LocalYieldPercent);
        (y.science, y.production)
    };
    assert_eq!(rates(sim.state(), B, home), (20, 20));
    assert_eq!(sim.state().players().get(B).unwrap().techs.count(), 2);
    let techs = sim.state().players().get(A).unwrap().techs;
    attack(&mut sim, unit, 8);
    let restored: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    assert_eq!(restored.players().get(A).unwrap().techs, techs);
    assert_eq!(restored.cities().get(home).unwrap().owner, A);
    assert_eq!(rates(&restored, A, home), (20, 20));
    assert_eq!(rates(&restored, A, other), (0, 0));
    assert_eq!(rates(&restored, B, home), (0, 0));
}

#[test]
fn building_legacies_reach_new_foundations_but_reset_on_every_transfer() {
    let r = stock_rules();
    let (sim, (old, new)) = scenario(&[Major, Major], |w| {
        let old = found(w, A, 4);
        found(w, B, 19);
        for legacy in [
            Legacy::Libraries,
            Legacy::WorkshopCulture,
            Legacy::FactoryProduction,
        ] {
            w.retire_person(A, legacy, None);
        }
        let new = found(w, A, 11);
        w.retire_person(B, Legacy::Universities, None);
        let output = |w: &WorldMut<'_>, city, k| {
            economy::building_output(w.state(), city, k).unwrap() - r.building(k).yields
        };
        for city in [old, new] {
            w.set_city_luxury_amenities(city, 1);
            assert_eq!(output(w, city, BuildingKind::Library).science, 100);
            assert_eq!(output(w, city, BuildingKind::Workshop).culture, 300);
            assert_eq!(output(w, city, BuildingKind::Factory).production, 200);
        }
        w.transfer_city(old, B);
        assert_eq!(output(w, old, BuildingKind::Library).science, 0);
        assert_eq!(output(w, old, BuildingKind::University).science, 0);
        w.transfer_city(old, A);
        assert_eq!(output(w, old, BuildingKind::Library).science, 0);
        assert_eq!(output(w, old, BuildingKind::Workshop).culture, 0);
        assert_eq!(output(w, old, BuildingKind::Factory).production, 0);
        // A second Mausoleum activation adds one new copy to both cities.
        w.retire_person(A, Legacy::AdditionalWorkshopCulture, None);
        w.retire_person(A, Legacy::AdditionalFactoryProduction, None);
        (old, new)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    for (city, n) in [(old, 1), (new, 2)] {
        assert_eq!(
            view.building_output(city, BuildingKind::Workshop)
                .unwrap()
                .culture,
            300 * n
        );
        assert_eq!(
            view.building_output(city, BuildingKind::Factory)
                .unwrap()
                .production,
            r.building(BuildingKind::Factory).yields.production + 200 * n
        );
    }
}

#[test]
fn repairing_hypatias_campus_does_not_grant_her_bonus_to_later_foundations() {
    scenario(&[Major, Major], |w| {
        let old = found(w, A, 4);
        found(w, B, 19);
        complete(
            w,
            old,
            District {
                kind: DistrictKind::Campus,
                plot: plot(5),
            },
        );
        let campus = w.board().district(plot(5)).unwrap();
        w.retire_person(A, Legacy::Libraries, Some(campus));
        w.set_district_pillaged(campus, true);
        w.repair_district(campus);
        let new = found(w, A, 11);
        w.set_city_luxury_amenities(old, 1);
        w.set_city_luxury_amenities(new, 1);
        let library = |city| {
            economy::building_output(w.state(), city, BuildingKind::Library)
                .unwrap()
                .science
        };
        assert_eq!(library(old), library(new) + 100);
    });
}

#[test]
fn completing_a_dam_restores_food_across_the_city_during_a_drought() {
    use c6_sim::state::disasters::EventLocation;
    scenario(&[Major, Major], |w| {
        let city = found(w, A, 5);
        found(w, B, 19);
        let farm = plot(3);
        w.claim_plot_for_city(city, farm);
        let mut area = [farm; 7];
        area[1..].copy_from_slice(&w.board().geometry().neighbors_raw(farm));
        let food = |w: &WorldMut<'_>| economy::plot_yields(w.state(), farm, Some(A)).food;
        let before = food(w);
        w.start_drought(0, EventLocation::Continent(0), area);
        assert_eq!(food(w), before - 100);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::Dam,
                plot: plot(6),
            },
        );
        assert_eq!(food(w), before);
    });
}
