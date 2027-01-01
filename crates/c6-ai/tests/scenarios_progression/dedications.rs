use super::*;
use c6_core::{BeliefId, BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind, WonderKind};
use c6_rules::{
    Age,
    Dedication::{self, *},
    Era::*,
};
use c6_sim::progression::{self, ages};
use c6_sim::state::ProductionItem;
use c6_sim::{CityOrder, CombatOrder, ProgressionOrder};

fn dedicate(w: &mut WorldMut<'_>, age: Age, choices: &[Dedication]) {
    w.set_age(A, age);
    w.clear_dedications(A);
    for &d in choices {
        w.set_dedication(A, d);
    }
}

fn score(w: &WorldMut<'_>) -> u32 {
    w.state().players().get(A).unwrap().ages.era_score
}

#[test]
fn offers_follow_world_era_but_explicit_heroic_choices_can_repeat() {
    let early = [
        FreeInquiry,
        PenBrushAndVoice,
        Monumentality,
        ExodusOfTheEvangelists,
    ];
    let middle = [HicSuntDracones, ReformTheCoinage, HeartbeatOfSteam, ToArms];
    let late = [
        WishYouWereHere,
        SkyAndStars,
        BodyguardOfLies,
        AutomatonWarfare,
    ];
    for (era, expected) in [
        (Classical, early),
        (Medieval, early),
        (
            Renaissance,
            [
                Monumentality,
                ExodusOfTheEvangelists,
                HicSuntDracones,
                ReformTheCoinage,
            ],
        ),
        (Industrial, middle),
        (Modern, middle),
        (
            Atomic,
            [HeartbeatOfSteam, ToArms, WishYouWereHere, BodyguardOfLies],
        ),
        (Information, late),
        (Future, late),
    ] {
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_era(A, Future);
            dedicate(w, Age::Dark, &[FreeInquiry]);
            w.set_era_score(A, 25);
            ages::advance(w, era);
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.available_dedications().collect::<Vec<_>>(), expected);
        assert_eq!(view.player().ages.dedication_choices, 3);
        assert_eq!(
            sim.state()
                .players()
                .get(B)
                .unwrap()
                .ages
                .dedication_choices,
            1
        );
        let dedication = expected[0];
        let cmd = Command::Progression(ProgressionOrder::ChooseDedication { dedication });
        for _ in 0..3 {
            sim.execute(A, cmd.clone()).unwrap();
            assert!(
                !PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .available_dedications()
                    .any(|d| d == dedication)
            );
        }
        assert!(sim.validate(A, &cmd).is_err());
        assert!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .ages
                .dedications
                .iter()
                .eq([dedication; 3])
        );
        assert!(!sim.obligations(A).contains(&Obligation::ChooseDedication));
    }
}

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

#[test]
fn construction_quests_filter_by_yield_slots_prerequisite_era_and_domain() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        dedicate(w, Age::Normal, &[FreeInquiry]);
        complete(w, city, ProductionItem::Building(BuildingKind::Library));
        assert_eq!(score(w), 1);
        w.pillage_building(city, BuildingKind::Library);
        complete(
            w,
            city,
            ProductionItem::RepairBuilding(BuildingKind::Library),
        );
        assert_eq!(score(w), 1);
        dedicate(w, Age::Dark, &[PenBrushAndVoice]);
        complete(w, city, ProductionItem::Building(BuildingKind::Monument));
        assert_eq!(score(w), 1);
        complete(
            w,
            city,
            ProductionItem::Building(BuildingKind::Amphitheater),
        );
        assert_eq!(score(w), 2);
        dedicate(w, Age::Dark, &[HeartbeatOfSteam]);
        complete(w, city, ProductionItem::Building(BuildingKind::Workshop));
        assert_eq!(score(w), 2);
        complete(w, city, ProductionItem::Building(BuildingKind::Factory));
        assert_eq!(score(w), 3);
        dedicate(w, Age::Normal, &[SkyAndStars]);
        let hangar = r.buildings.iter().find(|b| b.key == "hangar").unwrap().kind;
        complete(w, city, ProductionItem::Building(hangar));
        // The dedication is awarded by recruitment, independently of
        // recording a timeline moment. The Amphitheater earns the next point.
        w.set_computer_difficulty(A, Some(c6_rules::Difficulty::Prince));
        let class = c6_rules::GreatPersonClass::Writer;
        progression::great_people::initialize(w);
        let cost = progression::great_people::quote(w.state(), A, class)
            .unwrap()
            .points_cost;
        w.change_person_points(A, class, (cost - 1) * 100);
        progression::great_people::settle_great_people(w, A);
        assert_eq!(score(w), 6);
        dedicate(w, Age::Normal, &[WishYouWereHere]);
        ages::quests::artifact_extracted(w, A);
        assert_eq!(score(w), 7);
        use c6_sim::state::EraQuest;
        let scores = w.state().players().get(A).unwrap().ages.scores();
        assert_eq!(scores.moments(), 1);
        for source in [
            EraQuest::ScienceBuilding,
            EraQuest::CultureBuilding,
            EraQuest::IndustrialBuilding,
            EraQuest::AerodromeBuilding,
            EraQuest::GreatPerson,
            EraQuest::Artifact,
        ] {
            assert_eq!(scores.quests.points(source), 1, "{source:?}");
        }
        ages::advance(w, Classical);
        let first = w.state().players().get(A).unwrap().ages;
        assert_eq!(first.previous_scores[0], scores);
        assert!(!first.dedications.contains(WishYouWereHere as usize));
        ages::quests::artifact_extracted(w, A);
        assert_eq!(score(w), 7);
        ages::record(w, A, ages::Moment::Veteran);
        ages::advance(w, Medieval);
        let a = w.state().players().get(A).unwrap().ages;
        assert_eq!(a.previous_scores[1], scores);
        assert_eq!(a.previous_scores[0].moments(), 2);
        assert_eq!(a.scores().quests, scores.quests);
    });
}

#[test]
fn golden_quests_require_the_georgian_trait() {
    for age in [Age::Golden, Age::Heroic, Age::Normal, Age::Dark] {
        for leader in [None, Some(c6_rules::Leader::Tamar)] {
            scenario(&[PlayerKind::Major; 2], |w| {
                w.set_leader(A, leader);
                dedicate(w, age, &[FreeInquiry]);
                assert!(progression::boost_tech(w, A, TechKind::Mining));
                assert_eq!(score(w), 0);
                assert!(progression::boost_tech(w, A, TechKind::Archery));
                assert!(!progression::boost_tech(w, A, TechKind::Archery));
                assert_eq!(score(w), u32::from(!age.is_golden() || leader.is_some()));
                assert_eq!(
                    w.state().players().get(A).unwrap().tech_progress[TechKind::Archery.index()],
                    if age.is_golden() { 2400 } else { 1900 }
                );
            });
        }
    }
}

#[test]
fn golden_monumentality_prices_civilian_purchases_and_preserves_population_requirement() {
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.set_faith(A, 30000);
        dedicate(w, Age::Golden, &[Monumentality]);
        assert!(
            economy::faith_purchase_cost_hundredths(w.state(), city, UnitKind::Settler).is_err()
        );
        w.set_city_population(city, 2);
        city
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(UnitKind::Settler),
            c6_sim::economy::Currency::Faith
        ),
        Some(11000)
    );
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(UnitKind::Builder),
            c6_sim::economy::Currency::Faith
        ),
        Some(7000)
    );
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
    assert_eq!(
        economy::gold_purchase_cost_hundredths(
            sim.state(),
            city,
            ProductionItem::Unit(UnitKind::Builder)
        ),
        Some(14000)
    );
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Unit(UnitKind::Builder),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().faith, 23000);
    let u = sim.state().players().get(A).unwrap().units[0];
    assert_eq!(
        c6_sim::movement::max_movement(sim.state(), u),
        MovementPoints::from_whole(4)
    );
}

#[test]
fn golden_adjacency_mirrors_and_culture_require_intact_specialties() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        w.set_river(plot(3), c6_core::Direction::East);
        complete(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::CommercialHub,
                plot: plot(3),
            },
        );
        let before = economy::city_yields(w.state(), city);
        dedicate(w, Age::Heroic, &[FreeInquiry, PenBrushAndVoice]);
        let after = economy::city_yields(w.state(), city);
        assert_eq!(after.science - before.science, 200);
        assert_eq!(after.culture - before.culture, 100);
        let d = w.state().board().district(plot(3)).unwrap();
        w.set_district_pillaged(d, true);
        let ruined = economy::city_yields(w.state(), city);
        assert_eq!(ruined.science, before.science);
        assert_eq!(ruined.culture, before.culture);
    });
}

#[test]
fn exodus_spreads_belong_to_new_units_and_prophet_points_are_per_empire() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, A, 10);
        // A follows B's religion and is still earning Great Prophet points.
        let founder_city = found(w, B, 18);
        let faith = w.insert_religion(c6_sim::state::Religion {
            id: c6_core::ReligionId::NONE,
            holy_city: founder_city,
            founder: B,
            founder_belief: BeliefId::Tithe,
            follower_belief: BeliefId::WorkEthic,
            worship: None,
            enhancer: None,
        });
        w.add_city_religion_pressure(city, faith, 500);
        dedicate(w, Age::Heroic, &[ExodusOfTheEvangelists]);
        let inq = r.units.iter().find(|d| d.key == "inquisitor").unwrap().kind;
        for (x, kind) in [(3, UnitKind::Missionary), (4, UnitKind::Apostle), (5, inq)] {
            complete(w, city, ProductionItem::Unit(kind));
            let uid = *w.state().players().get(A).unwrap().units.last().unwrap();
            assert_eq!(w.state().units().get(uid).unwrap().religion, Some(faith));
            assert_eq!(w.state().units().get(uid).unwrap().charges, 5);
            w.move_unit(uid, plot(x));
            assert_eq!(
                c6_sim::movement::max_movement(w.state(), uid),
                MovementPoints::from_whole(6)
            );
        }
        progression::great_people::settle_great_people(w, A);
        assert_eq!(
            w.state().players().get(A).unwrap().gp_points
                [c6_rules::GreatPersonClass::Prophet as usize],
            400
        );
    });
}

#[test]
fn exploration_counts_each_continent_and_wonder_once_across_sight_rebuilds() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        dedicate(w, Age::Dark, &[HicSuntDracones]);
        w.set_continent(plot(2), 1);
        w.set_continent(plot(3), 1);
        w.set_natural_wonder(plot(3), c6_core::NaturalWonderKind::new(0));
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(score(&w), 9); // Two quest events and first discovery of the wonder.
    w.set_continent(plot(10), 2);
    spawn(&mut w, A, UnitKind::Scout, 10);
    for _ in 0..2 {
        c6_sim::visibility::refresh_all(&mut w);
        assert_eq!(score(&w), 16); // Another quest event plus world-first continent discovery.
    }
}

#[test]
fn space_boosts_and_automaton_grant_fire_once_in_the_game_era() {
    let r = stock_rules();
    for era in [Information, Future] {
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            dedicate(w, Age::Dark, &[]);
            w.set_era_score(A, 25);
            ages::advance(w, era);
        });
        for dedication in [SkyAndStars, AutomatonWarfare, BodyguardOfLies] {
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::ChooseDedication { dedication }),
            )
            .unwrap();
        }
        let p = sim.state().players().get(A).unwrap();
        let info = ["satellites", "nuclear_fusion", "nanotechnology"];
        let future = ["smart_materials", "predictive_systems", "offworld_mission"];
        for tech in &r.techs {
            let expected = if era == Information { info } else { future };
            assert_eq!(
                p.tech_boosts.contains(tech.kind.index()),
                expected.contains(&tech.key.as_str()),
                "{}",
                tech.key
            );
        }
        assert_eq!(p.units.len(), 1);
        let robot = sim.state().units().get(p.units[0]).unwrap();
        assert_eq!(
            r.unit(robot.kind).promotion_class,
            c6_rules::UnitClass::GiantDeathRobot
        );
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for (resource, x) in [(ResourceKind::Uranium, 1), (ResourceKind::Aluminum, 3)] {
            let def = r.resource(resource);
            w.grant_tech(A, def.reveal_tech.unwrap());
            w.set_resource(plot(x), resource);
            w.set_improvement(plot(x), def.improvement);
        }
        economy::collect_strategic_resources(&mut w, A);
        let stock = &w.state().players().get(A).unwrap().strategic_stock;
        assert_eq!(
            stock[ResourceKind::Uranium.index()],
            r.resource(ResourceKind::Uranium).extraction + 4
        );
        assert_eq!(
            stock[ResourceKind::Aluminum.index()],
            r.resource(ResourceKind::Aluminum).extraction + 2
        );
        let fighter = spawn(&mut w, A, UnitKind::Fighter, 2);
        assert_eq!(
            c6_sim::modifiers::unit_bonus(
                w.state(),
                w.state().units().get(fighter).unwrap(),
                c6_rules::Channel::ExperiencePercent
            ),
            100
        );
    }
}

#[test]
fn overseas_settlements_naval_and_embarked_units_use_exploration_bonuses() {
    scenario(&[PlayerKind::Major; 2], |w| {
        for (x, continent) in [(2, 1), (9, 1), (17, 2)] {
            w.set_continent(plot(x), continent);
        }
        found(w, A, 2);
        dedicate(w, Age::Golden, &[HicSuntDracones]);
        let home = found(w, A, 9);
        let foreign = found(w, A, 17);
        for (city, population, loyalty) in [(home, 1, 0), (foreign, 4, 2)] {
            assert_eq!(w.state().cities().get(city).unwrap().population, population);
            assert_eq!(
                c6_sim::modifiers::Evaluation::for_city(w.state(), city).sum_i32(
                    c6_rules::TargetKind::City,
                    c6_rules::Channel::LoyaltyPerTurn
                ),
                loyalty
            );
        }
        let galley = spawn(w, A, UnitKind::Galley, 4);
        let land = spawn(w, A, UnitKind::Warrior, 5);
        w.set_unit_embarked(land, true);
        for unit in [galley, land] {
            let boosted = c6_sim::movement::max_movement(w.state(), unit);
            dedicate(w, Age::Normal, &[HicSuntDracones]);
            assert_eq!(
                boosted,
                c6_sim::movement::max_movement(w.state(), unit).add_signed_whole(2)
            );
            dedicate(w, Age::Golden, &[HicSuntDracones]);
        }
    });
}

#[test]
fn wonder_tourism_requires_governor_park_tourism_does_not() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        w.complete_wonder(WonderKind::Pyramids, city, plot(3));
        let tourism =
            |w: &WorldMut<'_>| progression::culture::player_tourism_per_turn(w.state(), A);
        let base = tourism(w);
        let plots = [plot(4), plot(5), plot(6), plot(7)];
        for p in plots {
            w.set_feature(p, c6_rules::Feature::Woods);
        }
        w.create_park(c6_sim::state::works::Park {
            founder: A,
            city,
            plots,
        });
        let park = tourism(w) - base;
        assert!(park > 0);
        dedicate(w, Age::Golden, &[WishYouWereHere]);
        assert_eq!(tourism(w), base + 2 * park);
        let governor = c6_rules::GovernorKind::Victor;
        w.appoint_governor(A, governor);
        w.assign_governor(A, governor, city);
        for _ in 0..governor.turns_to_establish() {
            assert_eq!(tourism(w), base + 2 * park);
            w.advance_governors(A);
        }
        assert_eq!(tourism(w), base + 2 * park + 1);
    });
}

#[test]
fn combat_quests_count_formation_and_attacking_robot() {
    let r = stock_rules();
    use c6_rules::MilitaryFormation::*;
    for (choice, formation, points) in [
        // Defeating a larger formation also earns one historic moment.
        (ToArms, Corps, 2),
        (ToArms, Army, 3),
        (ToArms, Single, 0),
        (AutomatonWarfare, Single, 1),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 14);
            w.set_war(A, B, true);
            dedicate(w, Age::Dark, &[choice]);
            let target = spawn(w, B, UnitKind::Warrior, 6);
            w.set_unit_hp(target, 1);
            w.set_unit_formation(target, formation);
            let robot = r
                .units
                .iter()
                .find(|u| u.key == "giant_death_robot")
                .unwrap()
                .kind;
            spawn(w, A, robot, 5)
        });
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: unit,
                plot: plot(6),
                mode: AttackMode::Ranged,
            }),
        )
        .unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, points);
        use c6_sim::state::EraQuest;
        let scores = sim.state().players().get(A).unwrap().ages.scores();
        assert_eq!(
            scores.quests.points(EraQuest::CorpsKilled),
            u32::from(formation == Corps)
        );
        assert_eq!(
            scores.quests.points(EraQuest::ArmyKilled),
            2 * u32::from(formation == Army)
        );
        assert_eq!(
            scores.quests.points(EraQuest::RobotKill),
            u32::from(choice == AutomatonWarfare)
        );
    }
}

#[test]
fn industrial_bonuses_mirror_science_and_distinguish_combat_units() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        w.set_terrain(plot(4), Terrain::Mountain, false);
        complete(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: plot(3),
            },
        );
        let before = economy::city_yields(w.state(), city);
        dedicate(w, Age::Heroic, &[HeartbeatOfSteam, ToArms]);
        let after = economy::city_yields(w.state(), city);
        assert_eq!(after.production - before.production, 100);
        let mut ctx = c6_sim::modifiers::Evaluation::for_city(w.state(), city);
        for (kind, pct) in [(UnitKind::Warrior, 15), (UnitKind::Builder, 0)] {
            ctx.target = Some(kind);
            assert_eq!(
                ctx.sum_i32(
                    c6_rules::TargetKind::City,
                    c6_rules::Channel::UnitProductionPercent
                ),
                pct
            );
        }
        for wonder in &r.wonders {
            w.clear_city_queue(city);
            w.append_city_order(
                city,
                c6_sim::state::ProductionOrder {
                    item: ProductionItem::Wonder {
                        kind: wonder.kind,
                        plot: plot(5),
                    },
                    cost: 100000,
                    progress: 0,
                    fraction: 0,
                },
            );
            let pct = c6_sim::modifiers::Evaluation::for_city(w.state(), city).sum_i32(
                c6_rules::TargetKind::City,
                c6_rules::Channel::WonderProductionPercent,
            );
            assert_eq!(
                pct,
                if (Industrial..=Information).contains(&wonder.era) {
                    10
                } else {
                    0
                }
            );
        }
    });
}

#[test]
fn shared_alliance_sight_awards_a_new_continent_once() {
    use c6_sim::state::diplomacy::{Deal, Terms};
    let (mut sim, ()) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            w.set_world_era(Renaissance);
            w.set_continent(plot(3), 1);
            w.set_continent(plot(12), 2);
            found(w, A, 3);
            found(w, B, 12);
            found(w, C, 20);
            w.set_met(A, B);
            w.add_deal(Deal {
                from: A,
                to: B,
                terms: Terms {
                    alliance: Some(c6_rules::Alliance::Military),
                    ..Default::default()
                },
                active: true,
                expires: 31,
            });
            w.set_alliance_points(A, B, 316);
            w.set_active_player(C);
        },
    );
    let mut state = sim.snapshot();
    dedicate(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        Age::Normal,
        &[HicSuntDracones],
    );
    sim = Simulator::from_snapshot(state);
    sim.execute(C, Command::EndTurn).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(score(&w), 3);
    c6_sim::visibility::refresh_all(&mut w);
    assert_eq!(score(&w), 3);
}

#[test]
fn sky_and_stars_doubles_air_strike_experience_before_the_cap() {
    let r = stock_rules();
    let strike = |age| {
        let (mut sim, plane) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 17);
            w.set_world_era(Information);
            dedicate(w, age, &[SkyAndStars]);
            if let Some(resource) = r.unit(UnitKind::Bomber).prereq_resource {
                w.set_strategic_stock(A, resource, 50);
            }
            complete(w, city, ProductionItem::Unit(UnitKind::Bomber));
            spawn(w, B, UnitKind::Infantry, 6);
            w.set_war(A, B, true);
            let plane = w.state().flights()[0].unit;
            w.reset_unit_movement(plane);
            plane
        });
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: plane,
                mode: AttackMode::Bombard,
                plot: plot(6),
            }),
        )
        .unwrap();
        sim.state().units().get(plane).unwrap().xp
    };
    let base = strike(Age::Normal);
    assert!(base > 0);
    assert_eq!(strike(Age::Golden), (2 * base).min(10));
}

#[test]
fn harbor_free_inquiry_waits_for_the_first_resource_survey() {
    let fish = ResourceKind::Fish;
    let shore = plot(6);
    let sea = plot(7);
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 4);
        found(w, B, 18);
        dedicate(w, Age::Golden, &[FreeInquiry]);
        w.set_terrain(shore, Terrain::Coast, false);
        w.claim_plot_for_city(city, shore);
        complete(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Harbor,
                plot: shore,
            },
        );
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    // Isolate the interval before the first survey of the adjacent hex.
    s.world_mut(&mut context).set_plot_visible(A, sea, false);
    s.world_mut(&mut context).set_plot_discovered(A, sea, false);
    s.world_mut(&mut context)
        .set_remembered_plot(A, sea, Default::default());
    let check = |s: &GameState, amount, surveyed| {
        let bytes = serde_json::to_vec(s).unwrap();
        let restored: GameState = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(s, &restored);
        let sim = c6_sim::Simulator::from_snapshot(restored.clone());
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.remembered_plot(sea).is_some(), surveyed);
        let m = restored.players().get(A).unwrap().remembered[sea.index()];
        if surveyed {
            assert_eq!(
                m.resource,
                s.board().resource(sea).unwrap_or(ResourceKind::NONE)
            );
        } else {
            assert_eq!(m.owner_slot, c6_sim::state::RememberedPlot::NONE_OWNER);
            assert_eq!(m.resource, ResourceKind::NONE);
            assert_eq!(m.improvement, c6_core::ImprovementKind::NONE);
            assert_eq!(m.district_kind, DistrictKind::NONE);
            assert_eq!(m.wonder, WonderKind::NONE);
        }
        assert_eq!(
            view.district_site_yields(DistrictKind::Harbor, shore)
                .unwrap()
                .gold,
            amount
        );
        let district = restored.board().district(shore).unwrap();
        let output = economy::district_output(s, district).unwrap();
        assert_eq!((output.gold, output.science), (amount, amount));
        assert_eq!(Some(output), economy::district_output(&restored, district));
        let city = s.board().city_owner(shore).unwrap();
        assert_eq!(
            economy::city_yields(s, city),
            economy::city_yields(&restored, city)
        );
    };
    check(&s, 0, false);
    s.world_mut(&mut context)
        .set_terrain(sea, Terrain::Coast, false);
    check(&s, 0, false);
    s.world_mut(&mut context).set_resource(sea, fish);
    check(&s, 0, false);
    c6_sim::visibility::refresh_all(&mut s.world_mut(&mut context));
    check(&s, 100, true);
    let mut w = s.world_mut(&mut context);
    w.set_plot_visible(A, sea, false);
    // AdjacentSeaResource pairs the surveyed resource with live water.
    // Editing remembered terrain alone cannot change the bonus.
    w.set_remembered_terrain(A, sea, Terrain::Grassland);
    check(&s, 100, true);
    s.world_mut(&mut context)
        .set_remembered_terrain(A, sea, Terrain::Coast);
    check(&s, 100, true);
    s.world_mut(&mut context)
        .set_terrain(sea, Terrain::Grassland, false);
    check(&s, 0, true);
    s.world_mut(&mut context)
        .set_terrain(sea, Terrain::Coast, false);
    check(&s, 100, true);
    // Resource removal updates the surveyed resource layer even in fog.
    s.world_mut(&mut context)
        .set_resource(sea, ResourceKind::NONE);
    check(&s, 0, true);
}
