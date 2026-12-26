use super::*;
use c6_rules::Leader;
use c6_sim::progression;
use c6_sim::{CityOrder, ProgressionOrder, UnitOrder};
use c6_state::ProductionItem::{self, Building, District};

fn t(key: &str) -> c6_core::TechKind {
    stock_rules()
        .0
        .techs
        .iter()
        .find(|t| t.key == key)
        .unwrap()
        .kind
}
fn c(key: &str) -> c6_core::CivicKind {
    stock_rules()
        .0
        .civics
        .iter()
        .find(|t| t.key == key)
        .unwrap()
        .kind
}
fn eureka(s: &GameState, k: &str) -> bool {
    s.players()
        .get(A)
        .unwrap()
        .tech_boosts
        .contains(t(k).index())
}
fn inspiration(s: &GameState, k: &str) -> bool {
    s.players()
        .get(A)
        .unwrap()
        .civic_boosts
        .contains(c(k).index())
}
fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(stock_rules().0, w, &rt, city, item);
}

#[test]
fn cross_tree_rewards_chain_completion_and_skip_ineligible_targets() {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        assert!(!progression::boost_civic(r, w, A, ids.c_code_of_laws));
        assert!(!progression::boost_civic(r, w, A, c("future_civic")));
        assert!(!progression::boost_tech(r, w, A, ids.mining));
        let robotics = t("robotics");
        let tech = r.tech(robotics);
        let globalization = c("globalization");
        let mut p = w.player_mut(A).unwrap();
        p.tech_progress[robotics.index()] =
            progression::scaled_research_cost(tech.cost, tech.era, c6_rules::Era::Ancient) - 1;
        p.current_tech = Some(robotics);
        p.current_civic = Some(globalization);
        drop(p);
        assert_eq!(
            progression::credit_culture(r, w, A, 500000),
            Some(globalization)
        );
        assert!(eureka(w.state(), "robotics"));
        assert!(inspiration(w.state(), "synthetic_technocracy"));
        let p = w.state().players().get(A).unwrap();
        assert!(p.has_tech(robotics));
        assert_eq!(p.current_tech, None);
        assert!(!progression::boost_tech(r, w, A, robotics));
        for &(tech, civic) in &r.boosts.as_ref().unwrap().technology {
            if tech != robotics {
                w.player_mut(A).unwrap().current_tech = Some(tech);
                assert_eq!(progression::credit_science(r, w, A, 500000), Some(tech));
            }
            assert!(
                w.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .civic_boosts
                    .contains(civic.index())
            );
        }
    });
}

#[test]
fn government_tiers_are_exact_and_tier_four_grants_ninety_percent_before_rounding() {
    let (r, _) = stock_rules();
    for tier in 1..=4 {
        let gov = r.governments.iter().find(|g| g.tier == tier).unwrap();
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.player_mut(A)
                .unwrap()
                .civics
                .insert(gov.prereq_civic.unwrap().index());
        });
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::SetGovernment {
                government: gov.kind,
            }),
        )
        .unwrap();
        let s = sim.state();
        assert_eq!(eureka(s, "castles"), tier == 2);
        assert_eq!(eureka(s, "computers"), tier == 3);
        assert_eq!(
            s.players().get(A).unwrap().civic_progress[c("near_future_governance").index()],
            if tier == 4 { 334200 } else { 0 }
        );
    }
}

#[test]
fn plants_and_market_counts_are_checked_at_completion_including_purchases() {
    let (r, ids) = stock_rules();
    for (plant, goal) in [
        (ids.coal_plant, "refining"),
        (ids.oil_plant, "advanced_ballistics"),
        (ids.nuclear_plant, "nuclear_fusion"),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            complete(w, city, Building(plant));
            for other in ["refining", "advanced_ballistics", "nuclear_fusion"] {
                assert_eq!(eureka(w.state(), other), other == goal);
            }
        });
    }
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 3);
        let city = found(w, A, 9);
        found(w, B, 18);
        complete(w, first, Building(ids.market));
        complete(
            w,
            city,
            District {
                kind: ids.commercial_hub,
                plot: plot(10),
            },
        );
        let mut p = w.player_mut(A).unwrap();
        p.gold = 500000;
        p.techs
            .insert(r.building(ids.market).prereq_tech.unwrap().index());
        city
    });
    assert!(!inspiration(sim.state(), "guilds"));
    sim.execute(
        A,
        Command::City(CityOrder::PurchaseGold {
            city,
            item: Building(ids.market),
        }),
    )
    .unwrap();
    assert!(inspiration(sim.state(), "guilds"));
}

#[test]
fn specialty_counts_distinct_completed_types_and_university_uses_replacement_campus_site() {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 3);
        let second = found(w, A, 10);
        let leader = Some(Leader::Seondeok);
        let campus = r.leader(leader).unwrap().district(ids.campus);
        assert_ne!(campus, ids.campus);
        w.player_mut(A).unwrap().leader = leader;
        complete(
            w,
            first,
            District {
                kind: ids.aqueduct,
                plot: plot(2),
            },
        );
        assert!(eureka(w.state(), "military_engineering"));
        assert!(!inspiration(w.state(), "state_workforce"));
        complete(
            w,
            first,
            District {
                kind: campus,
                plot: plot(4),
            },
        );
        assert!(inspiration(w.state(), "state_workforce"));
        w.set_terrain(plot(5), Terrain::Mountain, false);
        complete(w, first, Building(ids.university));
        assert!(eureka(w.state(), "astronomy"));
        assert!(!eureka(w.state(), "printing"));
        complete(
            w,
            second,
            District {
                kind: campus,
                plot: plot(9),
            },
        );
        complete(w, second, Building(ids.university));
        assert!(eureka(w.state(), "printing"));
        assert!(inspiration(w.state(), "recorded_history"));
        complete(
            w,
            second,
            District {
                kind: ids.encampment,
                plot: plot(11),
            },
        );
        assert!(!eureka(w.state(), "mathematics"));
        w.claim_plot_for_city(second, plot(12));
        complete(
            w,
            second,
            District {
                kind: ids.theater_square,
                plot: plot(12),
            },
        );
        assert!(eureka(w.state(), "mathematics"));
    });
}

#[test]
fn growth_uses_individual_cities_for_ten_and_fifteen_and_the_whole_empire_for_six() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let other = found(w, A, 12);
        w.edit_city(other, |c| c.population = 4);
        for n in 2..=15 {
            assert!(economy::credit_food(w, city, 1000000));
            assert!(inspiration(w.state(), "early_empire"));
            assert_eq!(inspiration(w.state(), "civil_service"), n >= 10);
            assert_eq!(inspiration(w.state(), "urbanization"), n >= 15);
        }
    });
}

#[test]
fn visible_resources_gate_improvements_and_discovery_rechecks_operating_mines() {
    let (r, ids) = stock_rules();
    for pillaged in [false, true] {
        let (mut sim, (plain, mine, wheat)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 17);
            w.claim_plot_for_city(city, plot(5));
            w.set_resource(plot(4), ids.iron);
            w.set_resource(plot(5), ids.wheat);
            w.set_terrain(plot(4), Terrain::Grassland, true);
            w.player_mut(A).unwrap().techs.insert(ids.mining.index());
            (
                spawn(w, A, ids.builder, 2),
                spawn(w, A, ids.builder, 4),
                spawn(w, A, ids.builder, 5),
            )
        });
        for (builder, improvement) in [(plain, ids.farm), (mine, ids.mine), (wheat, ids.farm)] {
            sim.execute(
                A,
                Command::Unit(UnitOrder::ImproveTile {
                    builder,
                    improvement,
                }),
            )
            .unwrap();
            assert_eq!(eureka(sim.state(), "irrigation"), builder == wheat);
            assert_eq!(inspiration(sim.state(), "craftsmanship"), builder == wheat);
            assert!(!eureka(sim.state(), "iron_working"));
            assert!(!eureka(sim.state(), "wheel"));
        }
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_improvement_pillaged(plot(4), pillaged);
        w.player_mut(A).unwrap().current_tech = Some(ids.bronze_working);
        progression::credit_science(r, &mut w, A, 50000);
        assert_eq!(eureka(w.state(), "iron_working"), !pillaged);
        assert!(!eureka(w.state(), "wheel"));
    }
}

#[test]
fn scouting_meets_both_majors_and_minors_and_records_the_second_landmass() {
    let (_, ids) = stock_rules();
    let (sim, ()) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            w.set_continent(plot(2), 1);
            w.set_continent(plot(3), 2);
            w.set_natural_wonder(plot(1), c6_core::NaturalWonderKind::new(0));
            spawn(w, A, ids.scout, 2);
            spawn(w, B, ids.scout, 3);
            for i in 2..=4 {
                spawn(w, A, ids.scout, i * 4);
                spawn(w, PlayerId::new(i as _), ids.warrior, i * 4 + 1);
            }
        },
    );
    assert!(eureka(sim.state(), "astrology"));
    assert!(eureka(sim.state(), "writing"));
    assert!(
        sim.state()
            .players()
            .get(B)
            .unwrap()
            .tech_boosts
            .contains(ids.writing.index())
    );
    assert!(inspiration(sim.state(), "foreign_trade"));
    assert!(inspiration(sim.state(), "political_philosophy"));
    assert!(
        !sim.state()
            .players()
            .get(C)
            .unwrap()
            .tech_boosts
            .contains(ids.writing.index())
    );
}

#[test]
fn upgrade_counts_existing_and_replacement_units_once() {
    let (_, ids) = stock_rules();
    for existing in [1, 2] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 18);
            for x in 0..existing {
                spawn(w, A, ids.archer, 5 + x);
            }
            w.player_mut(A).unwrap().gold = 100000;
            w.player_mut(A).unwrap().techs.insert(ids.archery.index());
            spawn(w, A, ids.slinger, 4)
        });
        sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
            .unwrap();
        assert_eq!(eureka(sim.state(), "machinery"), existing == 2);
        assert_eq!(
            sim.state()
                .units()
                .iter()
                .filter(|(_, u)| u.kind == ids.archer)
                .count(),
            existing as usize + 1
        );
    }
}

#[test]
fn a_single_galley_never_suffices_and_unique_ship_replacements_count() {
    let (r, ids) = stock_rules();
    for leader in [None, Some(Leader::Harald)] {
        let kind = r.leader(leader).map_or(ids.galley, |l| l.unit(ids.galley));
        assert_eq!(kind == ids.galley, leader.is_none());
        scenario(&[PlayerKind::Major; 2], |w| {
            w.set_terrain(plot(4), Terrain::Coast, false);
            w.set_terrain(plot(9), Terrain::Coast, false);
            let a = found(w, A, 3);
            let b = found(w, A, 10);
            w.player_mut(A).unwrap().leader = leader;
            complete(w, a, ProductionItem::Unit(kind));
            assert!(!eureka(w.state(), "shipbuilding"));
            complete(w, b, ProductionItem::Unit(kind));
            assert!(eureka(w.state(), "shipbuilding"));
        });
    }
}

#[test]
fn corps_require_land_but_armadas_count_towards_combined_arms() {
    use c6_rules::MilitaryFormation::{Army, Corps};
    let (_, ids) = stock_rules();
    for army in [false, true] {
        for sea in [false, true] {
            let (mut sim, (primary, reinforcement)) = scenario(&[PlayerKind::Major; 2], |w| {
                found(w, A, 2);
                found(w, B, 18);
                w.player_mut(A).unwrap().civics.insert(
                    if army {
                        ids.c_mobilization
                    } else {
                        ids.c_nationalism
                    }
                    .index(),
                );
                let kind = if sea { ids.galley } else { ids.warrior };
                for x in [6, 7] {
                    if sea {
                        w.set_terrain(plot(x), Terrain::Coast, false);
                    }
                    let unit = spawn(w, A, kind, x);
                    w.edit_unit(unit, |u| u.formation = if army { Army } else { Corps });
                }
                let id = spawn(w, A, ids.warrior, 3);
                if army {
                    w.edit_unit(id, |u| u.formation = Corps);
                }
                (id, spawn(w, A, ids.warrior, 4))
            });
            sim.execute(
                A,
                Command::Unit(UnitOrder::MergeUnits {
                    primary,
                    reinforcement,
                }),
            )
            .unwrap();
            assert_eq!(eureka(sim.state(), "combined_arms"), army);
            assert_eq!(inspiration(sim.state(), "mobilization"), !army && !sea);
        }
    }
}

#[test]
fn hoplite_kills_trigger_on_attack_or_defense_including_barbarian_threshold() {
    let (r, ids) = stock_rules();
    let hoplite = r.leader(Some(Leader::Pericles)).unwrap().unit(ids.spearman);
    assert_ne!(hoplite, ids.spearman);
    for defense in [false, true] {
        let (mut sim, attacker) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
            |w| {
                found(w, A, 3);
                found(w, B, 17);
                w.set_war(A, C, true);
                let hero = spawn(w, A, hoplite, 6);
                let barb = spawn(w, C, ids.warrior, 7);
                w.player_mut(A).unwrap().barbarians_killed = 2;
                w.edit_unit(barb, |u| u.hp = 1);
                if defense { barb } else { hero }
            },
        );
        if defense {
            let mut s = sim.snapshot();
            let mut log = DeltaLog::new();
            let mut w = s.world_mut(&mut log);
            let plan = c6_sim::combat::prepare_unit_attack(
                r,
                w.state(),
                sim.runtime(),
                C,
                attacker,
                AttackMode::Melee,
                plot(6),
            )
            .unwrap();
            c6_sim::combat::apply_unit_attack(r, &mut w, sim.runtime(), plan);
            sim = Simulator::from_snapshot(s);
        } else {
            attack(&mut sim, attacker, 7);
        }
        assert!(eureka(sim.state(), "military_tactics"));
        assert!(eureka(sim.state(), "bronze_working"));
        assert_eq!(sim.state().players().get(A).unwrap().barbarians_killed, 3);
    }
}

#[test]
fn repair_rechecks_type_count_without_granting_improved_tile_counter() {
    let (_, ids) = stock_rules();
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        for x in [2, 4, 5] {
            w.claim_plot_for_city(city, plot(x));
            w.set_improvement(plot(x), ids.mine);
        }
        w.set_improvement_pillaged(plot(4), true);
        spawn(w, A, ids.builder, 4)
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::RepairImprovement,
        }),
    )
    .unwrap();
    assert!(eureka(sim.state(), "apprenticeship"));
    assert!(!inspiration(sim.state(), "craftsmanship"));
    assert!(!eureka(sim.state(), "wheel"));
}

#[test]
fn solar_farms_supply_local_power_until_pillaged_and_inspire_environmentalism() {
    let (r, ids) = stock_rules();
    let solar = r
        .improvements
        .iter()
        .find(|i| i.key == "solar_farm")
        .unwrap()
        .kind;
    let (mut sim, (city, builders)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(t("satellites").index());
        w.add_city_building(city, ids.research_lab);
        (
            city,
            [spawn(w, A, ids.builder, 2), spawn(w, A, ids.builder, 4)],
        )
    });
    for (i, builder) in builders.into_iter().enumerate() {
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: solar,
            }),
        )
        .unwrap();
        assert_eq!(inspiration(sim.state(), "environmentalism"), i == 1);
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        economy::power::settle(r, &mut w, A);
        let city_state = w.state().cities().get(city).unwrap();
        assert!(city_state.power_demand > 2);
        assert_eq!(
            city_state.power_supplied,
            city_state.power_demand.min((i as u16 + 1) * 2)
        );
        w.set_improvement_pillaged(plot(2), true);
        economy::power::settle(r, &mut w, A);
        assert_eq!(
            w.state().cities().get(city).unwrap().power_supplied,
            i as u16 * 2
        );
    }
}

#[test]
fn retired_people_still_count_for_enlightenment_and_each_class_grants_its_own_boost() {
    use c6_rules::GreatPersonClass::*;
    use progression::great_people::{Currency, Order};
    let (r, _) = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 19);
        w.player_mut(A).unwrap().gold = 20_000_000;
        progression::great_people::initialize(r, w);
    });
    for class in [Scientist, Merchant, Artist] {
        let person = sim.state().great_people().offer(class).unwrap().person;
        sim.execute(
            A,
            Command::GreatPerson(Order::Patronize(person, Currency::Gold)),
        )
        .unwrap();
        let s = sim.state();
        assert!(eureka(s, "education"));
        assert_eq!(inspiration(s, "mercantilism"), class != Scientist);
        assert_eq!(inspiration(s, "humanism"), class == Artist);
        assert_eq!(inspiration(s, "the_enlightenment"), class == Artist);
        let unit = s.great_people().past.last().unwrap().recipient.unwrap().1;
        let mut state = sim.snapshot();
        state.world_mut(&mut DeltaLog::new()).remove_unit(unit);
        sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    }
}

#[test]
fn ironclad_and_coal_mine_can_arrive_in_either_order() {
    let (_, ids) = stock_rules();
    for ship_first in [false, true] {
        let (mut sim, (city, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_terrain(plot(4), Terrain::Coast, false);
            let city = found(w, A, 3);
            found(w, B, 15);
            w.set_terrain(plot(2), Terrain::Plains, true);
            w.set_resource(plot(2), ids.coal);
            w.player_mut(A).unwrap().techs.insert(ids.mining.index());
            w.player_mut(A).unwrap().strategic_stock[ids.coal.index()] = 100;
            if ship_first {
                complete(w, city, ProductionItem::Unit(ids.ironclad));
            }
            (city, spawn(w, A, ids.builder, 2))
        });
        assert!(!eureka(sim.state(), "steel"));
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: ids.mine,
            }),
        )
        .unwrap();
        assert_eq!(eureka(sim.state(), "steel"), ship_first);
        if !ship_first {
            let mut state = sim.snapshot();
            complete(
                &mut state.world_mut(&mut DeltaLog::new()),
                city,
                ProductionItem::Unit(ids.ironclad),
            );
            assert!(eureka(&state, "steel"));
        }
    }
}

#[test]
fn overseas_airbase_and_breathtaking_neighborhood_use_the_completed_site() {
    let (r, _) = stock_rules();
    for qualifies in [false, true] {
        scenario(&[PlayerKind::Major; 2], |w| {
            w.set_continent(plot(2), 1);
            w.set_continent(plot(9), if qualifies { 2 } else { 1 });
            found(w, A, 2);
            let city = found(w, A, 10);
            let district = |key: &str| r.districts.iter().find(|d| d.key == key).unwrap().kind;
            complete(
                w,
                city,
                District {
                    kind: district("aerodrome"),
                    plot: plot(9),
                },
            );
            assert_eq!(inspiration(w.state(), "rapid_deployment"), qualifies);
            if qualifies {
                w.edit_city(city, |c| c.engineers.appeal = 4);
            }
            complete(
                w,
                city,
                District {
                    kind: district("neighborhood"),
                    plot: plot(11),
                },
            );
            assert_eq!(inspiration(w.state(), "conservation"), qualifies);
        });
    }
}
