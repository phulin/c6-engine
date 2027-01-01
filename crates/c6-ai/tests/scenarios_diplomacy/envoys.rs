use super::*;
use PlayerKind::{CityState as Minor, Major};
use c6_core::{BeliefId, DistrictKind, GovernmentKind, UnitKind};
use c6_core::{BuildingKind, ReligionId, Yields};
use c6_rules::{CityState, Content, DistrictRole, Leader};
use c6_sim::state::{ProductionItem as Item, Religion};

fn building(key: &str) -> BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}

fn minor(w: &mut WorldMut<'_>, pid: PlayerId, kind: CityState) {
    w.set_city_state_identity(pid, Some(kind));
    w.set_met(A, pid);
}

#[test]
fn only_varangian_harald_earns_influence_per_operating_stave_church() {
    scenario(&[Major, Major], |w| {
        let first = found(w, A, 2);
        let second = found(w, A, 7);
        w.set_leader(A, Some(Leader::Harald));
        let income = |w: &WorldMut<'_>| c6_sim::diplomacy::influence_per_turn(w.state(), A).unwrap();
        let base = income(w);
        for city in [first, second] {
            w.add_city_building(city, BuildingKind::StaveChurch);
        }
        assert_eq!(income(w), base);
        w.set_leader(A, Some(Leader::HaraldVarangian));
        assert_eq!(income(w), base + 200);
        w.pillage_building(second, BuildingKind::StaveChurch);
        assert_eq!(income(w), base + 100);
    });
}

#[test]
fn tamar_stacks_with_first_real_envoy_for_shared_foreign_majority_only() {
    let rules = stock_rules();
    let (mut sim, second) = scenario(&[Major, Major, Minor, Major], |w| {
        found(w, PlayerId::new(3), 17);
        let a = found(w, A, 2);
        let other = found(w, A, 7);
        let holy = found(w, B, 13);
        let minor_city = found(w, C, 21);
        minor(w, C, CityState::Kabul);
        let religion = w.insert_religion(Religion {
            id: ReligionId::NONE,
            founder: B,
            holy_city: holy,
            founder_belief: BeliefId::Tithe,
            follower_belief: BeliefId::WorkEthic,
            worship: None,
            enhancer: None,
        });
        for city in [a, other, minor_city] {
            w.add_city_religion_pressure(city, religion, 500);
        }
        w.set_leader(A, Some(Leader::Tamar));
        w.set_envoys_available(A, 3);
        w.add_active_policy(
            A,
            rules
                .policies
                .iter()
                .find(|b| b.key == "diplomatic_league")
                .unwrap()
                .kind,
        );
        other
    });
    let send = Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy { city_state: C });
    sim.execute(A, send.clone()).unwrap();
    assert_eq!(sim.state().effective_envoys(A, C), 3);
    sim.execute(A, send.clone()).unwrap();
    assert_eq!(sim.state().effective_envoys(A, C), 5);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .add_city_religion_pressure(second, ReligionId::NONE, 2000);
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(A, send).unwrap();
    assert_eq!(sim.state().effective_envoys(A, C), 6);
}

#[test]
fn tiers_include_replacements_and_pillaging_and_pre_ethiopia_trade() {
    let r = stock_rules();
    let old = Content {
        ethiopia: false,
        ..Content::INSTALLED
    }
    .compiled();
    assert!(
        !old.content
            .district_enabled(DistrictKind::DiplomaticQuarter)
    );
    assert!(!old.content.building_enabled(BuildingKind::Consulate));
    assert!(!old.content.building_enabled(BuildingKind::Chancery));
    assert_eq!(old.buildings.len(), r.buildings.len());
    for content in [r.content, old.content] {
        scenario_with_content(
            &[Major, Minor, Minor],
            c6_rules::GameSpeed::Standard,
            content,
            |w| {
                w.set_leader(A, Some(c6_rules::Leader::Saladin));
                let city = found(w, A, 2);
                minor(w, B, CityState::Hattusa);
                minor(w, C, CityState::Hunza);
                for key in [
                    "library",
                    "madrasa",
                    "research_lab",
                    "market",
                    "bank",
                    "lighthouse",
                    "shipyard",
                    "seaport",
                    "stock_exchange",
                ] {
                    w.add_city_building(city, building(key));
                }
                let before = economy::city_yields(w.state(), city);
                for (n, science, gold, old_science, old_gold) in
                    [(1, 2, 6, 2, 4), (2, 4, 14, 4, 8), (3, 7, 26, 6, 12)]
                {
                    for id in [B, C] {
                        w.add_envoys(A, id, n);
                    }
                    let diff = economy::city_yields(w.state(), city) - before;
                    let (science, gold) = if content.ethiopia {
                        (science, gold)
                    } else {
                        (old_science, old_gold)
                    };
                    assert_eq!(diff, Yields::whole(0, 0, gold, science, 0, 0));
                }
                if !content.ethiopia {
                    return;
                }
                w.pillage_building(city, building("madrasa"));
                let val = economy::city_yields(w.state(), city);
                w.remove_envoys(A, B, 6);
                assert_eq!(
                    val.science - economy::city_yields(w.state(), city).science,
                    500
                );
            },
        );
    }
}

#[test]
fn quarter_is_one_per_player_and_consulate_and_chancery_serve_each_category() {
    let r = stock_rules();
    let quarter = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::DiplomaticQuarter)
        .unwrap();
    let consulate = building("consulate");
    let chancery = building("chancery");
    scenario(&[Major, Minor, Minor], |w| {
        let home = found(w, A, 2);
        let other = found(w, A, 9);
        minor(w, B, CityState::Kumasi);
        minor(w, C, CityState::Kandy);
        let item = |x| Item::District {
            kind: quarter.kind,
            plot: plot(x),
        };
        w.grant_tech(A, quarter.prereq_tech.unwrap());
        w.grant_civic(A, r.building(chancery).prereq_civic.unwrap());
        assert!(economy::can_produce(w.state(), home, item(3)).is_ok());
        let first = w.state().players().get(A).unwrap().envoys_available;
        economy::complete_item(w, home, item(3));
        assert_eq!(
            w.state().players().get(A).unwrap().envoys_available,
            first + 1
        );
        assert!(economy::can_produce(w.state(), other, item(10)).is_err());
        assert!(economy::can_produce(w.state(), home, Item::Building(chancery)).is_err());
        for kind in [consulate, chancery] {
            assert!(economy::can_produce(w.state(), home, Item::Building(kind)).is_ok());
            economy::complete_item(w, home, Item::Building(kind));
        }
        let before = economy::city_yields(w.state(), home);
        for id in [B, C] {
            w.add_envoys(A, id, 6);
        }
        assert_eq!(
            economy::city_yields(w.state(), home) - before,
            Yields::whole(0, 0, 0, 0, 6, 6)
        );
        let income = |w: &mut WorldMut<'_>| {
            let start = w.state().players().get(A).unwrap().influence_points;
            c6_sim::diplomacy::settle_influence(w, A);
            w.state().players().get(A).unwrap().influence_points - start
        };
        assert_eq!(
            income(w),
            (i32::from(r.government(GovernmentKind::Chiefdom).influence) + 5) * 100
        );
        w.pillage_building(home, consulate);
        assert_eq!(
            income(w),
            (i32::from(r.government(GovernmentKind::Chiefdom).influence) + 3) * 100
        );
        assert_eq!(
            economy::city_yields(w.state(), home) - before,
            Yields::whole(0, 0, 0, 0, 4, 4)
        );
    });
}

#[test]
fn kilwa_tracks_actual_suzerainties_not_ties_and_stacks_in_its_own_city() {
    let r = stock_rules();
    let d = PlayerId::new(3);
    scenario(&[Major, Major, Minor, Minor], |w| {
        let host = found(w, A, 2);
        let other = found(w, A, 8);
        minor(w, C, CityState::Kumasi);
        minor(w, d, CityState::Caguana);
        w.add_city_building(other, building("amphitheater"));
        for id in [C, d] {
            w.add_envoys(A, id, 3);
            w.add_envoys(B, id, 3);
        }
        w.complete_wonder(r.suzerainty_wonder.unwrap(), host, plot(3));
        let culture = |w: &WorldMut<'_>, city| economy::city_yields(w.state(), city).culture;
        let base = culture(w, host);
        let outside = culture(w, other);
        // Each city's citizen contributes 76 ticks before Kilwa and amenities.
        // The percentage change truncates toward zero before display.
        assert_eq!(base, 844 * 100 / 256);
        w.remove_envoys(B, C, 1);
        assert_eq!(culture(w, host), (844 + 126) * 100 / 256);
        assert_eq!(culture(w, other), outside);
        w.remove_envoys(B, d, 1);
        assert_eq!(culture(w, host), (844 + 253) * 100 / 256);
        // The second city has -10% from amenities, additive with Kilwa.
        assert_eq!(outside, (1100 - 110) * 100 / 256);
        assert_eq!(culture(w, other), (1100 + 55) * 100 / 256);
        w.set_alive(C, false);
        assert_eq!(culture(w, other), (844 - 84) * 100 / 256);
    });
}

#[test]
fn production_is_filtered_before_chops_and_overflow_for_wonders_districts_and_units() {
    let r = stock_rules();
    scenario(&[Major, Minor, Minor], |w| {
        let city = found(w, A, 2);
        minor(w, B, CityState::Brussels);
        minor(w, C, CityState::Kabul);
        let prod = |w: &WorldMut<'_>| economy::city_yields(w.state(), city).production;
        let order = |w: &mut WorldMut<'_>, item| {
            w.set_city_queue(
                city,
                vec![c6_sim::state::ProductionOrder {
                    item,
                    progress: 0,
                    fraction: 0,
                    cost: 4000,
                }],
            )
        };
        let base = prod(w);
        let boosted_ticks = (base + 100) * 256 / 100 * 115 / 100;
        w.add_envoys(A, B, 3);
        w.complete_wonder(r.suzerainty_wonder.unwrap(), city, plot(3));
        let train = Item::Unit(UnitKind::Warrior);
        order(w, train);
        assert_eq!(prod(w), base);
        for item in [
            Item::Building(BuildingKind::Monument),
            Item::District {
                kind: DistrictKind::Campus,
                plot: plot(1),
            },
            Item::Wonder {
                kind: r.wonders[0].kind,
                plot: plot(1),
            },
        ] {
            order(w, item);
            assert_eq!(prod(w), boosted_ticks * 100 / 256);
        }
        order(w, train);
        w.add_envoys(A, C, 3);
        assert_eq!(prod(w), boosted_ticks * 100 / 256);
        economy::credit_production(w, city, 100);
        assert_eq!(w.state().cities().get(city).unwrap().queue[0].progress, 100);
        w.set_city_order_progress_only(city, 0, 3900);
        assert_eq!(economy::settle_city_activation(w, city), Some(train));
        assert_eq!(
            w.state().cities().get(city).unwrap().production_overflow,
            base - 100
        );
    });
}

#[test]
fn spy_defense_uses_target_hex_and_chancery_rewards_intercepted_level() {
    use super::espionage::{advance, operate, roll_seed, training};
    use c6_sim::espionage::{Order, Outcome};
    use c6_sim::state::espionage::Mission;
    let r = stock_rules();
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let mut sim = advance(sim.snapshot(), 8);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    let quarter = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::DiplomaticQuarter)
        .unwrap();
    let run = |x, consulate, rank, range| {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        economy::complete_item(
            &mut w,
            city,
            Item::District {
                kind: quarter.kind,
                plot: plot(x),
            },
        );
        if consulate {
            w.add_city_building(city, building("consulate"));
        }
        w.add_city_building(city, building("chancery"));
        w.set_spy_rank(A, 0, rank);
        w.set_gameplay_rng(roll_seed(range));
        let result = advance(s, 16);
        let outcome = result
            .state()
            .players()
            .get(A)
            .unwrap()
            .espionage
            .missions()
            .last()
            .unwrap()
            .initial;
        (
            outcome,
            result.state().players().get(B).unwrap().science_overflow,
        )
    };
    // A roll of 14 succeeds against base 14, but not through +2 or +3.
    assert_eq!(run(17, false, 0, 181..196), (Outcome::Success, 0));
    assert_eq!(run(14, false, 0, 181..196), (Outcome::SuccessMustEscape, 0));
    assert_eq!(run(14, true, 0, 181..196), (Outcome::Failure, 0));
    assert_eq!(run(14, true, 2, 0..1), (Outcome::Killed, 15000));
}

#[test]
fn production_forecasts_match_item_specific_rates_with_another_order_active() {
    use c6_sim::state::ProductionOrder;
    let r = stock_rules();
    for kind in [Major, Minor, PlayerKind::FreeCities] {
        let (sim, city) = scenario(&[kind, Minor, Major], |w| {
            let city = found(w, A, 2);
            found(w, B, 13);
            found(w, C, 21);
            if kind == Major {
                minor(w, B, CityState::Brussels);
                w.add_envoys(A, B, 3);
                w.complete_wonder(r.suzerainty_wonder.unwrap(), city, plot(3));
            }
            w.add_active_policy(A, c6_core::PolicyKind::Agoge);
            w.set_city_queue(
                city,
                vec![ProductionOrder {
                    item: Item::Building(BuildingKind::Monument),
                    progress: 1001,
                    fraction: 49,
                    cost: 6000,
                }],
            );
            w.set_city_suspended_orders(
                city,
                vec![ProductionOrder {
                    item: Item::Unit(UnitKind::Warrior),
                    progress: 333,
                    fraction: 17,
                    cost: 4000,
                }],
            );
            w.set_city_production_overflow_stored(city, 68);
            w.set_city_overflow_fraction(city, 21);
            city
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let (income, forecasts) = v.income_and_production();
        let rates = income.research();
        assert_eq!(
            rates,
            c6_sim::economy::treasury::research_yields(sim.state(), A)
        );
        assert_eq!(forecasts.len(), 1);
        let forecast = forecasts[0];
        assert_eq!(forecast.city().id, city);
        assert_eq!(forecast.yields(), v.city_yields(city));
        let unit = Item::Unit(UnitKind::Warrior);
        assert_eq!(
            economy::production_yield(sim.state(), city, unit) != forecast.yields().production,
            kind == Major
        );
        for item in [
            unit,
            Item::Unit(UnitKind::Archer),
            Item::Formation {
                kind: UnitKind::Warrior,
                rank: c6_rules::MilitaryFormation::Corps,
            },
            Item::Building(BuildingKind::Monument),
            Item::RepairBuilding(BuildingKind::Monument),
            Item::District {
                kind: DistrictKind::Campus,
                plot: plot(1),
            },
            Item::Wonder {
                kind: r.wonders[0].kind,
                plot: plot(1),
            },
            Item::Project(r.projects[0].kind),
            Item::District {
                kind: DistrictKind::Campus,
                plot: plot(21),
            },
        ] {
            assert_eq!(
                forecast.turns(item),
                v.production_turns(city, item),
                "{kind:?} {item:?}"
            );
        }
        assert!(
            forecast
                .unit_turns_with_bonus(UnitKind::Warrior, 100)
                .unwrap()
                < forecast.turns(unit).unwrap()
        );
    }
}

#[test]
fn envoy_tiers_wait_for_contact_and_resume_after_a_city_state_declares_war() {
    scenario(&[Major, Minor], |w| {
        let home = found(w, A, 2);
        w.set_city_state_identity(B, Some(CityState::Yerevan));
        for key in ["shrine", "temple", "consulate", "chancery"] {
            w.add_city_building(home, building(key));
        }
        let faith = |w: &WorldMut<'_>| economy::city_yields(w.state(), home).faith;
        let base = faith(w);
        w.add_envoys(A, B, 6);
        assert_eq!(faith(w), base);
        w.set_met(A, B);
        // One each for the capital and Shrine, two each for Temple and
        // Consulate, and three for the Chancery.
        assert_eq!(faith(w), base + 900);
        w.set_war(B, A, true);
        assert_eq!(w.state().effective_envoys(A, B), 6);
        assert_eq!(faith(w), base);
        w.set_war(B, A, false);
        assert_eq!(faith(w), base + 900);
        w.set_war(A, B, true);
        assert_eq!(w.state().effective_envoys(A, B), 0);
        w.set_war(A, B, false);
        assert_eq!(faith(w), base);
    });
}
