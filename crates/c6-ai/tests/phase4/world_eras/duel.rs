//! Decision replay across the seeded Duel's first countdown and alternate outcomes.
use super::*;
use c6_core::{CivicKind, GovernmentKind, TechKind};
use c6_rules::{Leader, MilitaryFormation};
use c6_sim::{MatchConfig, StockSetup};
const LEADERS: [Leader; 2] = [Leader::Trajan, Leader::QinShiHuang];
fn start() -> Simulator {
    Simulator::new_stock_with_leaders(MatchConfig::default(), &LEADERS)
}
fn reload(s: &GameState) -> Simulator {
    Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(s).unwrap()).unwrap())
}
fn last(s: &GameState) -> PlayerId {
    s.players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0
}
fn choose(dedication: Dedication) -> Command {
    Command::Progression(ProgressionOrder::ChooseDedication { dedication })
}

#[test]
fn default_duel_counts_every_award_and_replays_the_locked_countdown() {
    let mut driver = c6_ai::stock_heuristic_runner(start());
    let mut sim = start();
    let mut commands = 0;
    let mut totals = [A, B].map(|id| sim.state().players().get(id).unwrap().ages.era_score);
    let mut announced = None;
    let mut boosts = vec![];
    let mut transitions = vec![];
    let mut choices = vec![];
    let mut replay: Option<Simulator> = None;
    for turn in 1..=61 {
        let mut orders = vec![];
        driver
            .run_until_decisions(turn, |actor, _, decision, forced| {
                assert!(!forced);
                orders.push((actor, decision.clone()))
            })
            .unwrap();
        for (actor, decision) in orders {
            commands += 1;
            let before = [A, B].map(|id| {
                let p = sim.state().players().get(id).unwrap();
                (p.tech_boosts, p.civic_boosts)
            });
            let report = sim.execute_decision(actor, decision.clone()).unwrap();
            for (id, (techs, civics)) in [A, B].into_iter().zip(before) {
                let p = sim.state().players().get(id).unwrap();
                assert!(p.tech_boosts.is_superset(techs));
                assert!(p.civic_boosts.is_superset(civics));
                if sim.state().diplomacy().has_met(A, B) {
                    assert!(
                        p.has_tech(TechKind::Writing)
                            || p.tech_boosts.contains(TechKind::Writing.index())
                    );
                }
                for k in p.tech_boosts.iter_ones().filter(|&k| !techs.contains(k)) {
                    boosts.push((turn, id, sim.rules().techs[k].key.clone()));
                }
                for k in p.civic_boosts.iter_ones().filter(|&k| !civics.contains(k)) {
                    boosts.push((turn, id, sim.rules().civics[k].key.clone()));
                }
            }
            if let Some(copy) = &mut replay {
                assert_eq!(copy.execute_decision(actor, decision).unwrap(), report);
            }
            for event in report.events {
                match event {
                    GameEvent::EraCountdownStarted { transition_turn } => {
                        assert_eq!(transition_turn, sim.state().turn() + 10);
                        assert!((41..=61).contains(&transition_turn));
                        assert!(announced.replace(transition_turn).is_none());
                        assert_eq!(
                            PlayerView::from_simulator(&sim, A)
                                .unwrap()
                                .era_transition_turn(),
                            announced
                        );
                        replay = Some(reload(sim.state()));
                    }
                    GameEvent::EraScoreAwarded {
                        player,
                        points,
                        total,
                        ..
                    } => {
                        assert!(points > 0);
                        totals[player.index()] += points;
                        assert_eq!(totals[player.index()], total);
                    }
                    GameEvent::AgeStarted { player, age, era } => {
                        assert_eq!(era, Era::Classical);
                        assert_eq!(Some(sim.state().turn()), announced);
                        let score = totals[player.index()];
                        assert_eq!(
                            age,
                            match score {
                                0..=10 => Age::Dark,
                                11..=24 => Age::Normal,
                                _ => Age::Golden,
                            }
                        );
                        assert_eq!(
                            sim.state()
                                .players()
                                .get(player)
                                .unwrap()
                                .ages
                                .era_start_score,
                            score
                        );
                        transitions.push(player);
                    }
                    GameEvent::DedicationStarted { player, dedication } => {
                        assert_eq!(transitions, [A, B]);
                        assert!(dedication.offered(Era::Classical));
                        assert_eq!(dedication, Dedication::FreeInquiry);
                        assert_eq!(sim.state().turn(), 61);
                        choices.push(player);
                    }
                    _ => {}
                }
            }
        }
        assert!(driver.sim.state() == sim.state());
        for id in [A, B] {
            assert_eq!(
                sim.state().players().get(id).unwrap().ages.era_score,
                totals[id.index()]
            );
        }
        if choices.len() == 2 {
            break;
        }
    }
    assert_eq!(choices, [A, B]);
    assert!(replay.unwrap().state() == sim.state());
    assert_eq!(announced, Some(61));
    // The Galley cannot deliver its sighting to the visible land camp.
    // Both majors clear camps and reach three barbarian kills in Ancient.
    assert_eq!(
        boosts,
        [
            (1, A, "sailing".to_owned()),
            (13, B, "military_tradition".to_owned()),
            (13, B, "astrology".to_owned()),
            (19, A, "irrigation".to_owned()),
            (26, A, "military_tradition".to_owned()),
            (34, B, "bronze_working".to_owned()),
            (36, B, "early_empire".to_owned()),
            (47, A, "bronze_working".to_owned()),
            (47, B, "mercenaries".to_owned()),
            (55, A, "mysticism".to_owned()),
        ]
    );
    eprintln!("{commands} legal commands through Classical turn {announced:?}, scores {totals:?}");
}

#[test]
fn dark_age_philosophy_opens_a_wildcard_then_heroic_ends_the_card_and_quest() {
    let r = stock_rules();
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "monasticism")
        .unwrap()
        .kind;
    let mut state = start().snapshot();
    let seat = last(&state);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let settler = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == A && u.kind == c6_core::UnitKind::Settler)
        .unwrap()
        .0;
    let plot = lifecycle::can_found_city(r, w.state(), A, settler).unwrap();
    lifecycle::apply_found_city(&mut w, A, settler, plot, String::new());
    w.set_turn(60);
    w.set_active_player(seat);
    w.schedule_era_transition(61);
    w.edit_age(A, |a| a.era_score = 10);
    w.edit_age(B, |a| a.era_score = 31);
    let mut p = w.player_mut(A).unwrap();
    p.set_civics(r.civic(CivicKind::PoliticalPhilosophy).prereqs);
    p.insert_civic(CivicKind::CodeOfLaws);
    p.set_current_civic(Some(CivicKind::PoliticalPhilosophy));
    p.set_culture_overflow(100_000);
    let mut sim = reload(&state).with_runtime_verification(true);
    let events = sim.execute(seat, Command::EndTurn).unwrap().events;
    let pos = |e| events.iter().position(|event| event == &e).unwrap();
    assert!(
        pos(GameEvent::AgeStarted {
            player: A,
            age: Age::Dark,
            era: Era::Classical
        }) < pos(GameEvent::CivicCompleted {
            player: A,
            civic: CivicKind::PoliticalPhilosophy
        })
    );
    let qin = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(qin.player().ages.age, Age::Golden);
    assert_eq!(qin.era_thresholds(), (50, 64));
    assert!(!qin.available_policies().contains(&card));
    let rome = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(rome.era_thresholds(), (19, 33));
    assert!(rome.available_policies().contains(&card));
    assert!(
        rome.available_governments()
            .contains(&GovernmentKind::Autocracy)
    );
    let policy = Command::Progression(ProgressionOrder::SetPolicies {
        policies: vec![card],
    });
    assert!(sim.validate(A, &policy).is_err());
    let d = Dedication::PenBrushAndVoice;
    sim.execute(A, choose(d)).unwrap();
    let government = Command::Progression(ProgressionOrder::SetGovernment {
        government: GovernmentKind::Autocracy,
    });
    let events = sim.execute(A, government).unwrap().events;
    assert!(
        events.contains(&GameEvent::EraScoreAwarded {
            player: A,
            points: 3,
            total: 15,
            dedication: None
        }),
        "{events:?}"
    );
    sim.execute(A, policy.clone()).unwrap();
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(120);
    w.set_active_player(seat);
    w.schedule_era_transition(121);
    w.edit_age(A, |a| a.era_score = 33);
    let mut sim = reload(&s).with_runtime_verification(true);
    let events = sim.execute(seat, Command::EndTurn).unwrap().events;
    let pos = |e| events.iter().position(|event| event == &e).unwrap();
    assert!(
        pos(GameEvent::DedicationEnded {
            player: A,
            dedication: d
        }) < pos(GameEvent::AgeStarted {
            player: A,
            age: Age::Heroic,
            era: Era::Medieval
        })
    );
    assert!(sim.state().players().get(A).unwrap().has_policy(card));
    super::super::congress::finish(&mut sim);
    let p = sim.state().players().get(A).unwrap();
    assert!(!p.has_policy(card));
    assert_eq!(p.ages.dedication_choices, 3);
    assert!(sim.validate(A, &policy).is_err());
    let mut replay = reload(sim.state());
    for dedication in [Dedication::Monumentality, d, Dedication::FreeInquiry] {
        let report = sim.execute(A, choose(dedication)).unwrap();
        assert_eq!(replay.execute(A, choose(dedication)).unwrap(), report);
        assert!(sim.validate(A, &choose(dedication)).is_err());
    }
    assert!(sim.state() == replay.state());

    // Medieval choices are deliberately reversed relative to the catalog.
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(seat);
    w.set_turn(180);
    w.schedule_era_transition(181);
    let mut next = reload(&state).with_runtime_verification(true);
    let report = next.execute(seat, Command::EndTurn).unwrap();
    assert_eq!(
        report,
        Simulator::from_snapshot(state)
            .execute(seat, Command::EndTurn)
            .unwrap()
    );
    let expired: Vec<_> = report
        .events
        .into_iter()
        .filter_map(|event| match event {
            GameEvent::DedicationEnded {
                player: A,
                dedication,
            } => Some(dedication),
            _ => None,
        })
        .collect();
    assert_eq!(
        expired,
        [Dedication::Monumentality, d, Dedication::FreeInquiry]
    );
    assert!(
        next.state()
            .players()
            .get(A)
            .unwrap()
            .ages
            .dedications
            .iter()
            .next()
            .is_none()
    );
}

#[test]
fn last_era_victory_ends_bonuses_before_extended_play_only_in_future() {
    for era in [Era::Information, Era::Future] {
        let mut s = start().snapshot();
        let seat = last(&s);
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(500);
        w.edit_congress(|c| c.next_session = 511);
        w.set_active_player(seat);
        w.set_world_era(era);
        w.edit_age(A, |a| {
            a.age = Age::Golden;
            a.era_score = 117;
            a.dedications.insert(Dedication::SkyAndStars as usize);
        });
        w.edit_age(B, |a| a.age = Age::Dark);
        let mut sim = reload(&s).with_runtime_verification(true);
        let events = sim.execute(seat, Command::EndTurn).unwrap().events;
        assert!(sim.state().victory().is_some(), "{events:?}");
        let ended = events.iter().position(|e| {
            matches!(
                e,
                GameEvent::DedicationEnded {
                    player: A,
                    dedication: Dedication::SkyAndStars
                }
            )
        });
        let victory = events
            .iter()
            .position(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
            .unwrap();
        assert_eq!(ended.is_some(), era == Era::Future);
        assert!(ended.is_none_or(|i| i < victory));
        sim.execute(A, Command::OneMoreTurn).unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.ages.era_score, 117);
        assert_eq!(p.ages.age.is_golden(), era == Era::Information);
        assert_eq!(
            sim.state().players().get(B).unwrap().ages.age == Age::Dark,
            era == Era::Information
        );
    }
}

#[test]
fn later_start_omits_ancient_shift_and_obsoletes_land_formations_only() {
    let mut state = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        StockSetup {
            leaders: &LEADERS,
            start_era: Era::Atomic,
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for (id, bonus) in [(A, 2), (B, 1)] {
        let p = w.state().players().get(id).unwrap();
        assert_eq!(ages::thresholds(p), (14, 28));
        let before = p.ages.era_score;
        for naval in [false, true] {
            for rank in [MilitaryFormation::Corps, MilitaryFormation::Army] {
                for _ in 0..2 {
                    ages::record(
                        &mut w,
                        id,
                        ages::Moment::First(c6_sim::state::MomentKey::Formation { naval, rank }),
                    );
                }
            }
        }
        assert_eq!(
            w.state().players().get(id).unwrap().ages.era_score,
            before + 2 * bonus
        );
    }
}
