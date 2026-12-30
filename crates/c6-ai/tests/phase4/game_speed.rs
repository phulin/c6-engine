use super::*;
use c6_core::{BuildingKind, CivicKind, PolicyKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Era, GameSpeed};
use c6_sim::MatchConfig;

#[test]
fn speed_scaling_overrides_calendar_and_fixed_point_boundaries() {
    for (speed, cost, limit, half, slight, durations, first, last) in [
        (
            GameSpeed::Online,
            50,
            250,
            66,
            80,
            [5, 8, 10, 19, 20, 40],
            960,
            12,
        ),
        (
            GameSpeed::Quick,
            67,
            330,
            87,
            90,
            [5, 9, 12, 24, 25, 50],
            720,
            12,
        ),
        (
            GameSpeed::Standard,
            100,
            500,
            100,
            100,
            [5, 10, 15, 29, 30, 60],
            480,
            6,
        ),
        (
            GameSpeed::Epic,
            150,
            750,
            125,
            110,
            [10, 15, 20, 39, 40, 80],
            300,
            6,
        ),
        (
            GameSpeed::Marathon,
            300,
            1500,
            200,
            120,
            [15, 25, 30, 59, 60, 120],
            180,
            1,
        ),
    ] {
        assert_eq!(speed.cost_multiplier(), cost);
        assert_eq!(speed.turn_limit(), limit);
        assert_eq!(speed.elapsed_months(1), first);
        assert_eq!(
            speed.elapsed_months(limit + 1) - speed.elapsed_months(limit),
            last
        );
        assert_eq!(speed.half(100), half);
        assert_eq!(speed.slight(100), slight);
        assert_eq!([5, 10, 15, 29, 30, 60].map(|n| speed.half(n)), durations);
        assert_eq!(speed.adjust(37), 37 * cost / 100);
        assert_eq!(speed.adjust_q8(37 * 256 + 3), (37 * 256 + 3) * cost / 100);
        assert_eq!(speed.inverse(37), 3700 / cost);
        assert_eq!(speed.inverse_q8(37 * 256 + 3), (37 * 256 + 3) * 100 / cost);
    }
    assert_eq!(GameSpeed::Quick.adjust(-1), -1);
    assert_eq!(GameSpeed::Online.adjust_q8(-3), -1);
    assert_eq!(GameSpeed::Marathon.adjust_q8(i32::MAX), i32::MAX);
}

#[test]
fn setup_preserves_explicit_turn_limit_and_stock_is_opt_in() {
    let cfg = MatchConfig {
        turn_limit: 97,
        ..Default::default()
    };
    assert_eq!(
        Simulator::new_stock(cfg).state().game_speed(),
        GameSpeed::Standard
    );
    let quick = Simulator::new_stock_with_setup(
        cfg,
        c6_sim::StockSetup {
            speed: GameSpeed::Quick,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(quick.state().turn_limit(), 97);
    let speed = GameSpeed::Online;
    let sim = Simulator::new_stock_with_setup(
        cfg.with_stock_turn_limit(speed),
        c6_sim::StockSetup {
            speed,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(sim.state().turn_limit(), 250);
    let restored = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    assert_eq!(
        PlayerView::from_simulator(&restored, A)
            .unwrap()
            .game_speed(),
        speed
    );
    assert_eq!(restored.state(), sim.state());
}

#[test]
fn durations_scale_fully_scores_scale_slightly_and_countdown_always_lasts_ten_turns() {
    for (speed, earliest, latest, thresholds) in [
        (GameSpeed::Online, 20, 30, (8, 19)),
        (GameSpeed::Quick, 26, 40, (9, 22)),
        (GameSpeed::Standard, 40, 60, (11, 25)),
        (GameSpeed::Epic, 60, 90, (12, 27)),
        (GameSpeed::Marathon, 120, 180, (13, 30)),
    ] {
        for (duration, advanced) in [(earliest, true), (latest, false)] {
            let (mut sim, ()) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
                spawn(w, A, UnitKind::Settler, 2);
                spawn(w, B, UnitKind::Settler, 19);
                if advanced {
                    w.edit_player_facts(A, |facts| facts.era = Era::Classical);
                }
                w.set_turn(duration - 11);
            });
            assert_eq!(
                c6_sim::progression::ages::thresholds_at_speed(
                    PlayerView::from_simulator(&sim, A).unwrap().player(),
                    PlayerView::from_simulator(&sim, A).unwrap().game_speed()
                ),
                thresholds
            );
            for expected in [None, Some(duration + 1)] {
                for actor in [A, B] {
                    sim.execute(actor, Command::EndTurn).unwrap();
                }
                assert_eq!(sim.state().era_transition_turn(), expected);
            }
        }
    }
}

#[test]
fn policy_unlock_uses_separate_speed_rows_and_charges_only_a_valid_change() {
    for (speed, expected) in GameSpeed::ALL.into_iter().zip([40, 60, 85, 130, 260]) {
        let (mut sim, ()) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            found(w, A, 3);
            found(w, B, 19);
            w.set_turn(4);
            w.edit_player_facts(A, |p| {
                p.civics.insert(CivicKind::CodeOfLaws.index());
            });
            w.edit_player(A, |p| {
                p.last_policy_change = Some(1);
                *p.active_policies_mut() = vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning];
                p.set_gold(expected * 100 - 1);
            });
        });
        let cost =
            |sim: &Simulator| c6_sim::progression::policy_unlock_cost(sim.rules(), sim.state(), A);
        assert_eq!(cost(&sim), expected * 100);
        let change = Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![PolicyKind::Discipline],
        });
        let mut state = sim.snapshot();
        assert!(sim.execute(A, change.clone()).is_err());
        assert_eq!(sim.state(), &state);
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_player(A, |player| player.set_gold(expected * 100));
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(A, change).unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.gold, 0);
        assert_eq!(p.last_policy_change, Some(4));
        assert_eq!(cost(&sim), 0);
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::SetPolicies {
                policies: vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning],
            }),
        )
        .unwrap();
        assert_eq!(cost(&sim), 0);
    }
}

#[test]
fn growth_research_and_boosts_scale_before_or_after_fractional_truncation() {
    use c6_sim::progression;
    for (speed, food, culture, tech, boost, civic) in [
        (GameSpeed::Online, 16, 10, 72, 27, 10),
        (GameSpeed::Quick, 22, 13, 96, 37, 13),
        (GameSpeed::Standard, 33, 20, 144, 56, 20),
        (GameSpeed::Epic, 50, 30, 216, 85, 30),
        (GameSpeed::Marathon, 101, 60, 432, 170, 60),
    ] {
        let (sim, ()) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            w.edit_city(city, |c| c.population = 3);
            assert_eq!(economy::food_threshold_at_speed(3, speed), food * 100);
            assert!(!economy::credit_food(w, city, food * 100 - 1));
            assert!(economy::credit_food(w, city, 1));
            assert_eq!(
                economy::border_culture_cost_at_speed(1, speed),
                culture * 100
            );
            assert!(progression::boost_tech(w, A, TechKind::IronWorking));
            w.edit_player(A, |p| {
                assert_eq!(p.tech_progress[TechKind::IronWorking.index()], boost * 100);
                p.set_current_tech(Some(TechKind::IronWorking));
                p.set_current_civic(Some(CivicKind::CodeOfLaws));
            });
            assert_eq!(
                progression::credit_science(w, A, (tech - boost) * 100 - 1),
                None
            );
            assert_eq!(
                progression::credit_science(w, A, 1),
                Some(TechKind::IronWorking)
            );
            assert_eq!(progression::credit_culture(w, A, civic * 100 - 1), None);
            assert_eq!(
                progression::credit_culture(w, A, 1),
                Some(CivicKind::CodeOfLaws)
            );
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.technology_cost(TechKind::IronWorking), Some(tech * 100));
        assert_eq!(v.civic_cost(CivicKind::CodeOfLaws), Some(civic * 100));
    }
    // 33 * 120% * 150% gives 59, whereas dropping the fraction early gives 58.
    assert_eq!(
        progression::research_cost_at_speed(33, Era::Classical, Era::Ancient, GameSpeed::Epic),
        5900
    );
}

#[test]
fn production_and_purchases_use_distinct_speed_rounding_for_buildings_and_units() {
    use c6_sim::state::ProductionItem::{Building, Project, Unit as Train};
    let r = stock_rules();
    for (speed, build, gold, faith, train, unit_gold, project) in [
        (GameSpeed::Online, 32, 130, 65, 20, 80, 450),
        (GameSpeed::Quick, 43, 170, 85, 26, 100, 603),
        (GameSpeed::Standard, 65, 260, 130, 40, 160, 900),
        (GameSpeed::Epic, 97, 390, 195, 60, 240, 1350),
        (GameSpeed::Marathon, 195, 780, 390, 120, 480, 2700),
    ] {
        let (mut sim, city) = scenario_at_speed(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            speed,
            |w| {
                let city = found(w, A, 2);
                found(w, B, 15);
                found(w, C, 21);
                w.edit_player(C, |player| {
                    player.city_state = Some(c6_rules::CityState::Valletta)
                });
                w.set_met(A, C);
                w.add_envoys(A, C, 3);
                w.edit_player_facts(A, |p| {
                    p.techs.insert(TechKind::Pottery.index());
                });
                w.edit_player(A, |p| {
                    p.set_gold(unit_gold * 100);
                    p.set_faith(faith * 100);
                });
                city
            },
        );
        let price = |item| economy::production_cost_hundredths(r, sim.state(), A, item);
        assert_eq!(price(Building(BuildingKind::Granary)), build * 100);
        assert_eq!(price(Train(UnitKind::Warrior)), train * 100);
        assert_eq!(
            price(Project(c6_core::ProjectKind::EarthSatellite)),
            project * 100
        );
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.purchase_cost(
                city,
                Building(BuildingKind::Granary),
                c6_sim::economy::Currency::Gold
            ),
            Some(gold * 100)
        );
        assert_eq!(
            view.purchase_cost(
                city,
                Train(UnitKind::Warrior),
                c6_sim::economy::Currency::Gold
            ),
            Some(unit_gold * 100)
        );
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::Building(BuildingKind::Granary),
                c6_sim::economy::Currency::Faith
            ),
            Some(faith * 100)
        );
        sim.execute(
            A,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Faith,
                city,
                item: c6_sim::state::ProductionItem::Building(BuildingKind::Granary),
            }),
        )
        .unwrap();
        sim.execute(
            A,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item: Train(UnitKind::Warrior),
            }),
        )
        .unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!((p.gold, p.faith), (0, 0));
    }
}

#[test]
fn quick_upgrade_and_queue_hold_scaled_iron_and_each_capacity_grant_rounds_separately() {
    let r = stock_rules();
    let (mut sim, (city, unit)) =
        scenario_at_speed(&[PlayerKind::Major; 2], GameSpeed::Quick, |w| {
            let city = found(w, A, 2);
            found(w, B, 17);
            let unit = spawn(w, A, UnitKind::Warrior, 3);
            w.add_city_building(city, BuildingKind::Barracks);
            let armory = r.buildings.iter().find(|b| b.key == "armory").unwrap().kind;
            w.add_city_building(city, armory);
            w.edit_player_facts(A, |p| {
                p.techs.insert(TechKind::IronWorking.index());
            });
            w.edit_player(A, |p| {
                p.strategic_stock[ResourceKind::Iron.index()] = 26;
                p.set_gold(7000);
            });
            (city, unit)
        });
    let item = c6_sim::state::ProductionItem::Unit(UnitKind::Swordsman);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.available_strategic_resource(ResourceKind::Iron), 13);
    assert_eq!(
        c6_sim::economy::stockpile::capacity(sim.rules(), sim.state(), v.player()),
        33 + 6 + 6
    );
    assert_eq!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap()
            .cost,
        6000
    );
    let plan = economy::actions::prepare_upgrade(r, sim.state(), A, unit).unwrap();
    assert_eq!(plan.gold_cost_hundredths, 7000);
    assert_eq!(plan.resource, Some((ResourceKind::Iron, 13)));
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
        .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.player().gold, 0);
    assert_eq!(view.available_strategic_resource(ResourceKind::Iron), 0);
}

#[test]
fn scaled_offer_and_nobel_grant_and_science_victory_fraction() {
    use c6_rules::{GreatPersonClass as Class, great_people::actions::Legacy};
    for (speed, cost, points, target) in [
        (GameSpeed::Online, 30, 50, 25),
        (GameSpeed::Quick, 40, 67, 34),
        (GameSpeed::Standard, 60, 100, 50),
        (GameSpeed::Epic, 90, 150, 75),
        (GameSpeed::Marathon, 180, 300, 150),
    ] {
        let (mut sim, ()) = scenario_at_speed(
            &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
            speed,
            |w| {
                found(w, A, 2);
                let city = found(w, B, 10);
                w.edit_city(city, |c| c.orbital_speed = 1);
                found(w, C, 20);
                c6_sim::progression::great_people::initialize(w);
                w.retire_person(C, Legacy::FreePersonPoints);
                w.edit_player(B, |p| {
                    p.space.space_stage = 4;
                    p.space.expedition_distance = target - 1;
                });
            },
        );
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let offer =
            c6_sim::progression::great_people::quote(sim.rules(), sim.state(), C, Class::Writer)
                .unwrap();
        assert_eq!(offer.points_cost, cost);
        assert_eq!(
            v.player().person_points_at_speed(Class::Writer, speed),
            points * 100
        );
        assert!(offer.can_recruit);
        assert_eq!(
            c6_rules::SpaceProject::distance(sim.world().game_speed()),
            target
        );
        assert!(lifecycle::evaluate_victory(sim.state()).is_none());
        sim.execute(A, Command::EndTurn).unwrap();
        assert_eq!(
            sim.state().victory().unwrap().kind,
            c6_sim::state::VictoryKind::Science
        );
    }
}
