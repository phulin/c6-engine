use super::*;
use c6_core::{GovernmentKind, UnitKind};
use c6_rules::{Difficulty::*, FoundingGrants, Leader};
use c6_sim::{MatchConfig, SeatDifficulty, StockSetup};

#[test]
fn opening_seat_fallback_and_human_overrides_preserve_map_stream_and_initial_visibility() {
    let cfg = MatchConfig::default();
    let seats = [
        SeatDifficulty {
            human: true,
            difficulty: None,
        },
        SeatDifficulty {
            human: false,
            difficulty: Some(King),
        },
        SeatDifficulty {
            human: false,
            difficulty: Some(Prince),
        },
    ];
    let setup = StockSetup {
        difficulty: Deity,
        seats: &seats,
        leaders: &[Leader::Montezuma, Leader::Montezuma],
        ..Default::default()
    };
    let sim = Simulator::new_stock_with_setup(cfg, setup).unwrap();
    let default = Simulator::new_stock_with_setup(
        cfg,
        c6_sim::StockSetup {
            leaders: setup.leaders,
            ..Default::default()
        },
    )
    .unwrap();
    let s = sim.state();
    assert_eq!(s.rng().map, default.state().rng().map);
    let unique = sim
        .rules()
        .leader(Some(Leader::Montezuma))
        .unwrap()
        .unit(UnitKind::Warrior);
    for (i, (difficulty, n)) in [(Deity, 2), (King, 3), (Prince, 3), (Deity, 6)]
        .into_iter()
        .enumerate()
    {
        let id = PlayerId::new(i as u32);
        let p = s.players().get(id).unwrap();
        assert_eq!(
            p.start_plot,
            default.state().players().get(id).unwrap().start_plot
        );
        assert_eq!(p.human_difficulty, (i == 0).then_some(Deity));
        assert_eq!(p.difficulty(), Some(difficulty));
        assert_eq!(p.current_civic, Some(c6_core::CivicKind::CodeOfLaws));
        assert_eq!(p.units.len(), n);
        assert_eq!(
            p.founding_grants,
            FoundingGrants {
                builders: u8::from(i == 1),
                settlers: 0,
                ..Default::default()
            }
        );
        for &uid in &p.units[1..] {
            let u = s.units().get(uid).unwrap();
            assert_eq!(u.kind, if i < 2 { unique } else { UnitKind::Warrior });
            assert!(p.visible.contains(u.plot.index()));
        }
    }
    let barbarian = s.players().get(PlayerId::new(4)).unwrap();
    assert_eq!(barbarian.computer_difficulty(), Some(Deity));
    assert_eq!(barbarian.gold, 0);
    assert_eq!(barbarian.current_civic, None);
    sim.runtime().verify_matches_rebuild(s).unwrap();
}

#[test]
fn opening_deity_grants_one_per_type_per_founding_after_reload_without_population_or_payment() {
    let mut sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        StockSetup {
            difficulty: Deity,
            ..Default::default()
        },
    )
    .unwrap()
    .with_runtime_verification(true);
    let p = sim.state().players().get(A).unwrap();
    let initial = p.gold;
    let settler = p.units[0];
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "First".into(),
        }),
    )
    .unwrap();
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let p = state.players().get(A).unwrap();
    assert_eq!(
        p.founding_grants,
        FoundingGrants {
            builders: 1,
            settlers: 1,
            ..Default::default()
        }
    );
    assert_eq!(p.difficulty(), Some(Deity));
    assert_eq!(p.gold, initial);
    let city = state.cities().get(p.capital).unwrap();
    assert_eq!(city.population, 1);
    let grants: Vec<_> = p
        .units
        .iter()
        .filter_map(|&id| state.units().get(id))
        .filter(|u| u.kind != UnitKind::Warrior)
        .collect();
    assert_eq!(grants.len(), 2);
    assert_eq!(
        (grants[0].kind, grants[1].kind),
        (UnitKind::Settler, UnitKind::Builder)
    );
    // The founder still occupies the center. The replacement Settler
    // can share its origin, but then the Builder's search encounters
    // both civilians and chooses a neighboring tile.
    assert_eq!(grants[0].plot, city.plot);
    assert_eq!(
        state.board().geometry().distance(grants[1].plot, city.plot),
        1
    );
    let mut settler = grants[0].id;
    for (n, expected) in [(2, 2), (3, 2)] {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let s = w.state();
        let plot = s
            .board()
            .geometry()
            .in_radius(s.players().get(A).unwrap().start_plot.unwrap(), 10)
            .map(|(p, _)| p)
            .find(|&p| {
                s.board().is_passable_land(p)
                    && s.board().owner(p).is_none()
                    && s.cities()
                        .iter()
                        .all(|(_, c)| s.board().geometry().distance(p, c.plot) >= 4)
                    && !s.units().iter().any(|(_, u)| u.plot == p)
            })
            .unwrap();
        w.move_unit(settler, plot);
        lifecycle::apply_found_city(&mut w, A, settler, plot, n.to_string());
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.founding_grants, FoundingGrants::default());
        let units: Vec<_> = p
            .units
            .iter()
            .filter_map(|&id| w.state().units().get(id))
            .collect();
        assert_eq!(
            units.iter().filter(|u| u.kind == UnitKind::Builder).count(),
            expected
        );
        let replacement = units.iter().find(|u| u.kind == UnitKind::Settler);
        assert_eq!(replacement.is_some(), n == 2);
        if let Some(next) = replacement {
            settler = next.id;
        }
    }
}

#[test]
fn opening_handicaps_scale_city_yields_and_combat_with_distinct_thresholds_and_origins() {
    use c6_core::Yields;
    use c6_rules::{Channel, TargetKind};
    use c6_sim::{
        combat::evaluate_unit_strength,
        modifiers::{self, EvalContext},
    };
    let r = stock_rules();
    let (sim, (city, uid, minor)) = scenario(&[PlayerKind::Major, PlayerKind::CityState], |w| {
        let city = found(w, A, 2);
        (
            city,
            spawn(w, A, UnitKind::Warrior, 4),
            spawn(w, B, UnitKind::Warrior, 18),
        )
    });
    let ctx = EvalContext::for_city(A, city);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(w.state().players().get(A).unwrap().difficulty(), None);
    let base = economy::city_yields(r, w.state(), city);
    for (human, difficulty, levels, strength, xp) in [
        (false, Warlord, 0, 0, 0),
        (false, Prince, 1, 0, 10),
        (false, King, 2, 1, 20),
        (false, Emperor, 3, 2, 30),
        (false, Immortal, 4, 3, 40),
        (false, Deity, 5, 4, 50),
        (true, Settler, 0, 3, 45),
        (true, Chieftain, 0, 2, 30),
        (true, Warlord, 0, 0, 0),
        (true, Prince, 0, 0, 0),
        (true, Deity, 0, 0, 0),
    ] {
        for id in [A, B] {
            let p = w.player_mut(id).unwrap();
            if human {
                p.set_human_difficulty(Some(difficulty));
            } else {
                p.set_computer_difficulty(Some(difficulty));
            }
            assert_eq!(p.human_difficulty, human.then_some(difficulty));
            assert_eq!(p.computer_difficulty(), (!human).then_some(difficulty));
        }
        let s = w.state();
        let bonus = modifiers::sum_yields(r, s, TargetKind::City, Channel::LocalYieldPercent, &ctx);
        assert_eq!(
            bonus,
            Yields {
                food: 0,
                production: 20 * levels,
                gold: 20 * levels,
                science: 8 * levels,
                culture: 8 * levels,
                faith: 8 * levels
            }
        );
        let y = economy::city_yields(r, s, city);
        assert_eq!(y.food, base.food);
        let production = base.production * 256 / 100;
        assert_eq!(
            y.production,
            (production + production * 20 * levels / 100) * 100 / 256
        );
        assert_eq!(y.gold, base.gold * (100 + 20 * levels) / 100);
        // The Palace and one citizen give 640 ticks of science. Each 8%
        // difficulty step is applied before conversion to hundredths.
        let science = [640, 691, 742, 793, 844, 896][levels as usize];
        assert_eq!(y.science, science * 100 / 256);
        for (id, cs, xp) in [(uid, strength, xp), (minor, 0, 0)] {
            let u = s.units().get(id).unwrap();
            assert_eq!(
                modifiers::unit_bonus(r, s, u, Channel::ExperiencePercent),
                xp
            );
            assert_eq!(
                evaluate_unit_strength(
                    c6_sim::World::from_parts(r, s, sim.runtime()),
                    id,
                    true,
                    AttackMode::Melee,
                    None,
                    u.plot,
                    plot(5)
                ),
                20 + cs
            );
        }
    }
}

#[test]
fn opening_prince_default_and_garrison_martial_law_bonuses_are_independent() {
    use c6_sim::diplomacy::loyalty::loyalty_per_turn_q8;
    let sim = Simulator::new_stock(MatchConfig::default());
    for (_, p) in sim.state().players().iter() {
        assert_eq!(p.computer_difficulty(), Some(Prince));
    }
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let capital = found(w, A, 2);
        found(w, B, 18);
        spawn(w, A, UnitKind::Warrior, 2);
        w.edit_city(capital, |c| c.occupied = true);
        capital
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (difficulty, bonus) in [
        (Settler, 7),
        (Chieftain, 7),
        (Warlord, 0),
        (King, 0),
        (Emperor, -3),
        (Deity, -3),
    ] {
        w.player_mut(A)
            .unwrap()
            .set_human_difficulty(Some(difficulty));
        assert_eq!(
            loyalty_per_turn_q8(c6_sim::World::from_parts(r, w.state(), sim.runtime()), city),
            (28 + bonus) * 256
        );
        w.player_mut(A)
            .unwrap()
            .set_computer_difficulty(Some(difficulty));
        assert_eq!(
            loyalty_per_turn_q8(c6_sim::World::from_parts(r, w.state(), sim.runtime()), city),
            28 * 256
        );
    }
}

#[test]
fn opening_district_combat_applies_each_participants_modifier_once() {
    use c6_sim::combat::{self, strikes};
    let r = stock_rules();
    let (sim, (city, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, B, 6);
        w.edit_city(city, |c| {
            c.strikes_remaining = 1;
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 5))
    });
    let forecasts = |s: &GameState| {
        let rt = sim.runtime();
        let attack = combat::prepare_unit_attack(
            c6_sim::World::from_parts(r, s, rt),
            A,
            attacker,
            AttackMode::Melee,
            plot(6),
        )
        .unwrap();
        let strike = strikes::prepare(
            c6_sim::World::from_parts(r, s, rt),
            B,
            strikes::Site::City(city),
            attacker,
        )
        .unwrap();
        (
            combat::forecast_attack(c6_sim::World::from_parts(r, s, rt), attack),
            strikes::forecast(c6_sim::World::from_parts(r, s, rt), strike),
        )
    };
    let (a, b) = forecasts(sim.state());
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(Chieftain));
    w.player_mut(B)
        .unwrap()
        .set_computer_difficulty(Some(Deity));
    let (c, d) = forecasts(w.state());
    assert_eq!(
        (c.attacker_strength, c.defender_strength),
        (a.attacker_strength + 2, a.defender_strength + 4)
    );
    assert_eq!(
        (d.attacker_strength, d.defender_strength),
        (b.attacker_strength + 4, b.defender_strength + 2)
    );
}

#[test]
fn advanced_opening_seeds_all_start_eras_then_founds_and_resumes() {
    use c6_rules::Era::*;
    let rules = stock_rules();
    for start_era in [
        Classical,
        Medieval,
        Renaissance,
        Industrial,
        Modern,
        Atomic,
        Information,
    ] {
        let mut sim = Simulator::new_stock_with_setup(
            MatchConfig::default(),
            StockSetup {
                start_era,
                ..Default::default()
            },
        )
        .unwrap()
        .with_runtime_verification(true);
        let s = sim.state();
        assert_eq!(s.start_era(), start_era);
        for (_, p) in s.players().iter() {
            let chiefdom = start_era == Classical
                && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState);
            assert_eq!(
                p.government,
                if chiefdom {
                    GovernmentKind::Chiefdom
                } else {
                    GovernmentKind::NONE
                }
            );
            if p.kind != PlayerKind::Major {
                assert!(p.active_policies.is_empty());
                assert!(!sim.obligations(p.id).iter().any(|x| matches!(
                    x,
                    Obligation::ConsiderGovernment | Obligation::ChoosePolicies
                )));
            }
        }
        assert_eq!(s.world_era(), start_era);
        assert_eq!(s.elapsed_turns(), 0);
        assert!(s.start_turn() > 1);
        let p = s.players().get(A).unwrap();
        assert_eq!(
            p.diplomatic_victory_points,
            start_era.opening().victory_points
        );
        assert!(
            rules
                .techs
                .iter()
                .filter(|t| t.era < start_era)
                .all(|t| p.has_tech(t.kind))
        );
        assert!(
            rules
                .civics
                .iter()
                .filter(|t| t.era < start_era)
                .all(|t| p.has_civic(t.kind))
        );
        let settler = p.units[0];
        assert_eq!(s.units().get(settler).unwrap().kind, UnitKind::Settler);
        sim.execute(
            A,
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: "Test".into(),
            }),
        )
        .unwrap();
        let state = sim.state();
        let capital = state.players().get(A).unwrap().capital;
        let city = state.cities().get(capital).unwrap();
        assert_eq!(city.population, start_era.opening().capital.population);
        assert_eq!(
            city.has_building(c6_core::BuildingKind::Monument),
            start_era >= Medieval
        );
        sim.runtime().verify_matches_rebuild(state).unwrap();
        let restored: GameState =
            bincode::deserialize(&bincode::serialize(state).unwrap()).unwrap();
        assert_eq!(restored.start_turn(), state.start_turn());
        assert_eq!(restored.start_era(), start_era);
    }
}

#[test]
fn advanced_opening_obsolescence_is_inclusive_and_ignores_later_research() {
    use c6_rules::Era::*;
    let r = stock_rules();
    assert_eq!(
        r.wonders
            .iter()
            .filter(|w| w.obsolete_start.is_some())
            .count(),
        49
    );
    for era in [
        Ancient,
        Classical,
        Medieval,
        Renaissance,
        Industrial,
        Modern,
        Atomic,
        Information,
    ] {
        let mut state = GameState::new_at_era(
            1,
            2,
            7,
            Board::new(24, 8, false, Terrain::Grassland),
            r.wonders.len(),
            c6_rules::GameSpeed::Standard,
            era,
            true,
        );
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.add_player(Player::new(
            A,
            "Test".to_owned(),
            PlayerKind::Major,
            192,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        let city = found(&mut w, A, 10);
        w.set_world_era(Future);
        let p = w.player_mut(A).unwrap();
        p.era = Future;
        for wonder in &r.wonders {
            let item = c6_sim::state::ProductionItem::Wonder {
                kind: wonder.kind,
                plot: plot(11),
            };
            let obsolete = wonder.obsolete_start.is_some_and(|e| era >= e);
            assert_eq!(
                economy::can_produce(r, &state, city, item)
                    == Err("wonder obsolete at configured start"),
                obsolete,
                "{era:?} {}",
                wonder.key
            );
            if obsolete {
                assert!(
                    economy::wonder_plots(
                        r,
                        &state,
                        state.cities().get(city).unwrap(),
                        state.players().get(A).unwrap(),
                        wonder.kind
                    )
                    .next()
                    .is_none()
                );
            }
        }
        let start = state.start_turn();
        state.world_mut(&mut context).set_turn(start + 6);
        assert!(!state.reached_turn_limit());
        state.world_mut(&mut context).set_turn(start + 7);
        assert!(state.reached_turn_limit());
    }
}

#[test]
fn human_advanced_start_review_expires_after_the_second_turn_and_does_not_use_chiefdom() {
    let mut sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        StockSetup {
            start_era: c6_rules::Era::Medieval,
            seats: &[SeatDifficulty {
                human: true,
                difficulty: None,
            }],
            ..Default::default()
        },
    )
    .unwrap()
    .with_runtime_verification(true);
    assert!(!sim.obligations(A).contains(&Obligation::ConsiderGovernment));
    let settler = sim.state().players().get(A).unwrap().units[0];
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Capital".into(),
        }),
    )
    .unwrap();
    let original = sim.snapshot();
    for offset in 0..=2 {
        let mut s = original.clone();
        let turn = s.start_turn() + offset;
        s.world_mut(&mut c6_sim::SimRuntime::setup()).set_turn(turn);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.policy_slots(), [0; 4]);
        assert_eq!(view.anarchy_turns(GovernmentKind::Chiefdom), 0);
        assert_eq!(
            sim.obligations(A).contains(&Obligation::ConsiderGovernment),
            offset <= 1
        );
        if offset <= 1 {
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::ConsiderGovernment),
            )
            .unwrap();
            assert!(!sim.obligations(A).contains(&Obligation::ConsiderGovernment));
        }
        let government = GovernmentKind::Oligarchy;
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::SetGovernment { government }),
        )
        .unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().government, government);
    }
}

#[test]
fn advanced_start_replacement_city_keeps_first_settlement_bonuses_through_capture_and_reload() {
    let r = stock_rules();
    let mut state = GameState::new_at_era(
        1,
        2,
        200,
        Board::new(24, 8, false, Terrain::Grassland),
        r.wonders.len(),
        c6_rules::GameSpeed::Standard,
        c6_rules::Era::Renaissance,
        true,
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for id in [A, B] {
        w.add_player(Player::new(
            id,
            "Test".to_owned(),
            PlayerKind::Major,
            192,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
    }
    let original = found(&mut w, A, 2);
    found(&mut w, B, 20);
    w.transfer_city(original, B);
    let replacement = found(&mut w, A, 8);
    let later = found(&mut w, A, 14);
    assert!(
        !w.state()
            .cities()
            .get(later)
            .unwrap()
            .first_city_at_founding
    );
    w.transfer_city(replacement, B);
    let sim = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
    );
    let restored = sim.state();
    sim.runtime().verify_matches_rebuild(restored).unwrap();
    let city = restored.cities().get(replacement).unwrap();
    assert!(city.first_city_at_founding && !city.is_original_capital);
    assert_eq!((city.owner, city.population), (B, 7));
    let mut control = restored.clone();
    control
        .world_mut(&mut context)
        .edit_city(replacement, |c| c.first_city_at_founding = false);
    assert_eq!(
        economy::city_housing(r, restored, replacement)
            - economy::city_housing(r, &control, replacement),
        4
    );
    assert_eq!(
        economy::city_net_amenities(r, restored, replacement)
            - economy::city_net_amenities(r, &control, replacement),
        3
    );
}
#[path = "opening/borders.rs"]
mod borders;

#[path = "opening/annexations.rs"]
mod annexations;

#[test]
fn free_cities_open_without_orders_then_choose_before_barbarians() {
    for barbarians in [true, false] {
        let mut sim = Simulator::new_stock_with_setup(
            MatchConfig {
                barbarians,
                ..Default::default()
            },
            StockSetup {
                difficulty: Deity,
                ..Default::default()
            },
        )
        .unwrap()
        .with_runtime_verification(true);
        let free = PlayerId::new(if barbarians { 5 } else { 4 });
        let s = sim.state();
        let seat = s.players().get(free).unwrap();
        assert_eq!(seat.kind, PlayerKind::FreeCities);
        assert_eq!(seat.computer_difficulty(), Some(Deity));
        assert!(seat.alive && seat.start_plot.is_none());
        assert!(seat.cities.is_empty() && seat.units.is_empty());
        assert_eq!(seat.discovered.iter_ones().count(), s.board().plot_count());
        assert!(seat.current_tech.is_none() && seat.current_civic.is_none());
        for (id, p) in s.players().iter() {
            let major = p.kind == PlayerKind::Major;
            assert_eq!(s.diplomacy().at_war(id, free), major);
            assert_eq!(s.is_at_war(free, id), major);
            if id != free {
                assert_eq!(s.diplomacy().has_met(id, free), major);
            }
        }
        let mut npc = c6_ai::NpcDriver::new();
        for i in 0..4 {
            let id = PlayerId::new(i);
            assert_eq!(sim.state().active_player(), id);
            sim.execute(id, Command::ForceEndTurn).unwrap();
        }
        assert_eq!(sim.state().active_player(), free);
        for _ in 0..3 {
            sim.execute_decision(free, npc.decide(&sim)).unwrap();
        }
        let p = sim.state().players().get(free).unwrap();
        assert!(p.current_tech.is_some() && p.current_civic.is_some());
        assert_eq!(
            sim.state().active_player(),
            if barbarians { PlayerId::new(4) } else { A }
        );
    }
}
