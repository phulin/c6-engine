use super::*;
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind,
};
use c6_rules::Leader;
use c6_sim::progression;
use c6_sim::state::ProductionItem::{self, Building, District};
use c6_sim::{CityOrder, ProgressionOrder, UnitOrder};

fn t(key: &str) -> c6_core::TechKind {
    stock_rules()
        .techs
        .iter()
        .find(|t| t.key == key)
        .unwrap()
        .kind
}
fn c(key: &str) -> c6_core::CivicKind {
    stock_rules()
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
    economy::complete_item(w, city, item);
}

#[test]
fn cross_tree_rewards_chain_completion_and_skip_ineligible_targets() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        assert!(!progression::boost_civic(w, A, CivicKind::CodeOfLaws));
        assert!(!progression::boost_civic(w, A, c("future_civic")));
        assert!(!progression::boost_tech(w, A, TechKind::Mining));
        let robotics = t("robotics");
        let tech = r.tech(robotics);
        let globalization = c("globalization");
        w.edit_player(A, |p| {
            p.tech_progress[robotics.index()] =
                progression::scaled_research_cost(tech.cost, tech.era, c6_rules::Era::Ancient) - 1;
            p.set_current_tech(Some(robotics));
            p.set_current_civic(Some(globalization));
        });
        assert_eq!(
            progression::credit_culture(w, A, 500000),
            Some(globalization)
        );
        assert!(eureka(w.state(), "robotics"));
        assert!(inspiration(w.state(), "synthetic_technocracy"));
        let p = w.state().players().get(A).unwrap();
        assert!(p.has_tech(robotics));
        assert_eq!(p.current_tech, None);
        assert!(!progression::boost_tech(w, A, robotics));
        for &(tech, civic) in &r.boosts.as_ref().unwrap().technology {
            if tech != robotics {
                w.edit_player(A, |player| player.set_current_tech(Some(tech)));
                assert_eq!(progression::credit_science(w, A, 500000), Some(tech));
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
    let r = stock_rules();
    for tier in 1..=4 {
        let gov = r.governments.iter().find(|g| g.tier == tier).unwrap();
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.edit_player_facts(A, |p| {
                p.civics.insert(gov.prereq_civic.unwrap().index());
            });
            w.edit_player(A, |p| {
                p.policy_unlocked_this_turn = true;
            });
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
    let r = stock_rules();
    for (plant, goal) in [
        (BuildingKind::CoalPowerPlant, "refining"),
        (BuildingKind::OilPowerPlant, "advanced_ballistics"),
        (BuildingKind::NuclearPowerPlant, "nuclear_fusion"),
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
        complete(w, first, Building(BuildingKind::Market));
        complete(
            w,
            city,
            District {
                kind: DistrictKind::CommercialHub,
                plot: plot(10),
            },
        );
        w.edit_player(A, |p| {
            p.set_gold(500000);
        });
        w.edit_player_facts(A, |p| {
            p.techs.insert(
                r.building(BuildingKind::Market)
                    .prereq_tech
                    .unwrap()
                    .index(),
            );
        });
        city
    });
    assert!(!inspiration(sim.state(), "guilds"));
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item: Building(BuildingKind::Market),
        }),
    )
    .unwrap();
    assert!(inspiration(sim.state(), "guilds"));
}

#[test]
fn specialty_counts_distinct_completed_types_and_university_uses_replacement_campus_site() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 3);
        let second = found(w, A, 10);
        let leader = Some(Leader::Seondeok);
        let campus = r.leader(leader).unwrap().district(DistrictKind::Campus);
        assert_ne!(campus, DistrictKind::Campus);
        w.edit_player_facts(A, |facts| facts.leader = leader);
        complete(
            w,
            first,
            District {
                kind: DistrictKind::Aqueduct,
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
        complete(w, first, Building(BuildingKind::University));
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
        complete(w, second, Building(BuildingKind::University));
        assert!(eureka(w.state(), "printing"));
        assert!(inspiration(w.state(), "recorded_history"));
        complete(
            w,
            second,
            District {
                kind: DistrictKind::Encampment,
                plot: plot(11),
            },
        );
        assert!(!eureka(w.state(), "mathematics"));
        w.claim_plot_for_city(second, plot(12));
        complete(
            w,
            second,
            District {
                kind: DistrictKind::TheaterSquare,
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
    for pillaged in [false, true] {
        let (mut sim, (plain, mine, wheat)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 17);
            w.claim_plot_for_city(city, plot(5));
            w.set_resource(plot(4), ResourceKind::Iron);
            w.set_resource(plot(5), ResourceKind::Wheat);
            w.set_terrain(plot(4), Terrain::Grassland, true);
            w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Mining.index()));
            (
                spawn(w, A, UnitKind::Builder, 2),
                spawn(w, A, UnitKind::Builder, 4),
                spawn(w, A, UnitKind::Builder, 5),
            )
        });
        for (builder, improvement) in [
            (plain, ImprovementKind::Farm),
            (mine, ImprovementKind::Mine),
            (wheat, ImprovementKind::Farm),
        ] {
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
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_improvement_pillaged(plot(4), pillaged);
        w.edit_player(A, |player| {
            player.set_current_tech(Some(TechKind::BronzeWorking))
        });
        progression::credit_science(&mut w, A, 50000);
        assert_eq!(eureka(w.state(), "iron_working"), !pillaged);
        assert!(!eureka(w.state(), "wheel"));
    }
}

#[test]
fn scouting_meets_both_majors_and_minors_and_records_the_second_landmass() {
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
            spawn(w, A, UnitKind::Scout, 2);
            spawn(w, B, UnitKind::Scout, 3);
            for i in 2..=4 {
                spawn(w, A, UnitKind::Scout, i * 4);
                spawn(w, PlayerId::new(i as _), UnitKind::Warrior, i * 4 + 1);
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
            .contains(TechKind::Writing.index())
    );
    assert!(inspiration(sim.state(), "foreign_trade"));
    assert!(inspiration(sim.state(), "political_philosophy"));
    assert!(
        !sim.state()
            .players()
            .get(C)
            .unwrap()
            .tech_boosts
            .contains(TechKind::Writing.index())
    );
}

#[test]
fn upgrade_counts_existing_and_replacement_units_once() {
    for existing in [1, 2] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 18);
            for x in 0..existing {
                spawn(w, A, UnitKind::Archer, 5 + x);
            }
            w.edit_player(A, |player| player.set_gold(100000));
            w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Archery.index()));
            spawn(w, A, UnitKind::Slinger, 4)
        });
        sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
            .unwrap();
        assert_eq!(eureka(sim.state(), "machinery"), existing == 2);
        assert_eq!(
            sim.state()
                .units()
                .iter()
                .filter(|(_, u)| u.kind == UnitKind::Archer)
                .count(),
            existing as usize + 1
        );
    }
}

#[test]
fn a_single_galley_never_suffices_and_unique_ship_replacements_count() {
    let r = stock_rules();
    for leader in [None, Some(Leader::Harald)] {
        let kind = r
            .leader(leader)
            .map_or(UnitKind::Galley, |l| l.unit(UnitKind::Galley));
        assert_eq!(kind == UnitKind::Galley, leader.is_none());
        scenario(&[PlayerKind::Major; 2], |w| {
            w.set_terrain(plot(4), Terrain::Coast, false);
            w.set_terrain(plot(9), Terrain::Coast, false);
            let a = found(w, A, 3);
            let b = found(w, A, 10);
            w.edit_player_facts(A, |facts| facts.leader = leader);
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
    for army in [false, true] {
        for sea in [false, true] {
            let (mut sim, (primary, reinforcement)) = scenario(&[PlayerKind::Major; 2], |w| {
                found(w, A, 2);
                found(w, B, 18);
                w.edit_player_facts(A, |facts| {
                    facts.civics.insert(
                        (if army {
                            CivicKind::Mobilization
                        } else {
                            CivicKind::Nationalism
                        })
                        .index(),
                    )
                });
                let kind = if sea {
                    UnitKind::Galley
                } else {
                    UnitKind::Warrior
                };
                for x in [6, 7] {
                    if sea {
                        w.set_terrain(plot(x), Terrain::Coast, false);
                    }
                    let unit = spawn(w, A, kind, x);
                    w.edit_unit(unit, |u| u.formation = if army { Army } else { Corps });
                }
                let id = spawn(w, A, UnitKind::Warrior, 3);
                if army {
                    w.edit_unit(id, |u| u.formation = Corps);
                }
                (id, spawn(w, A, UnitKind::Warrior, 4))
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
    let r = stock_rules();
    let hoplite = r
        .leader(Some(Leader::Pericles))
        .unwrap()
        .unit(UnitKind::Spearman);
    assert_ne!(hoplite, UnitKind::Spearman);
    for defense in [false, true] {
        let (mut sim, attacker) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
            |w| {
                found(w, A, 3);
                found(w, B, 17);
                w.set_war(A, C, true);
                let hero = spawn(w, A, hoplite, 6);
                let barb = spawn(w, C, UnitKind::Warrior, 7);
                w.edit_player(A, |player| player.barbarians_killed = 2);
                w.edit_unit(barb, |u| u.hp = 1);
                if defense { barb } else { hero }
            },
        );
        if defense {
            let mut s = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            let plan = c6_sim::combat::prepare_unit_attack(
                c6_sim::World::from_parts(r, w.state(), sim.runtime()),
                C,
                attacker,
                AttackMode::Melee,
                plot(6),
            )
            .unwrap();
            c6_sim::combat::apply_unit_attack(&mut w, plan);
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
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        for x in [2, 4, 5] {
            w.claim_plot_for_city(city, plot(x));
            w.set_improvement(plot(x), ImprovementKind::Mine);
        }
        w.set_improvement_pillaged(plot(4), true);
        spawn(w, A, UnitKind::Builder, 4)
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
    let r = stock_rules();
    let solar = r
        .improvements
        .iter()
        .find(|i| i.key == "solar_farm")
        .unwrap()
        .kind;
    let (mut sim, (city, builders)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        w.edit_player_facts(A, |facts| facts.techs.insert(t("satellites").index()));
        w.add_city_building(city, BuildingKind::ResearchLab);
        (
            city,
            [
                spawn(w, A, UnitKind::Builder, 2),
                spawn(w, A, UnitKind::Builder, 4),
            ],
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
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        economy::power::settle(&mut w, A);
        let city_state = w.state().cities().get(city).unwrap();
        assert!(city_state.power_demand > 2);
        assert_eq!(
            city_state.power_supplied,
            city_state.power_demand.min((i as u16 + 1) * 2)
        );
        w.set_improvement_pillaged(plot(2), true);
        economy::power::settle(&mut w, A);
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
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 19);
        w.edit_player(A, |player| player.set_gold(20_000_000));
        progression::great_people::initialize(w);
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
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .remove_unit(unit);
        sim = Simulator::from_snapshot(state);
    }
}

#[test]
fn ironclad_and_coal_mine_can_arrive_in_either_order() {
    for ship_first in [false, true] {
        let (mut sim, (city, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_terrain(plot(4), Terrain::Coast, false);
            let city = found(w, A, 3);
            found(w, B, 15);
            w.set_terrain(plot(2), Terrain::Plains, true);
            w.set_resource(plot(2), ResourceKind::Coal);
            w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Mining.index()));
            w.edit_player(A, |player| {
                player.strategic_stock[ResourceKind::Coal.index()] = 100
            });
            if ship_first {
                complete(w, city, ProductionItem::Unit(UnitKind::Ironclad));
            }
            (city, spawn(w, A, UnitKind::Builder, 2))
        });
        assert!(!eureka(sim.state(), "steel"));
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: ImprovementKind::Mine,
            }),
        )
        .unwrap();
        assert_eq!(eureka(sim.state(), "steel"), ship_first);
        if !ship_first {
            let mut state = sim.snapshot();
            complete(
                &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
                city,
                ProductionItem::Unit(UnitKind::Ironclad),
            );
            assert!(eureka(&state, "steel"));
        }
    }
}

#[test]
fn overseas_airbase_and_breathtaking_neighborhood_use_the_completed_site() {
    let r = stock_rules();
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
