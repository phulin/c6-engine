//! Decision replay across the seeded Duel's first countdown and alternate outcomes.
use super::*;
use c6_core::{CivicKind, GovernmentKind, TechKind};
use c6_rules::{Leader, MilitaryFormation};
use c6_sim::{MatchConfig, Roster};
const LEADERS: [Leader; 2] = [Leader::Trajan, Leader::QinShiHuang];
fn start() -> Simulator {
    Simulator::new_stock(MatchConfig {
        roster: Roster {
            leaders: &LEADERS,
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap()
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
        crate::offline::drive(&mut driver, turn, |actor, _, decision, forced| {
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
            let s = sim.state();
            let camps = s.tribes().iter().filter(|t| t.alive).count();
            sim.execute_decision(actor, decision.clone()).unwrap();
            let s = sim.state();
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
                    let tech = &s.rules().techs[k];
                    match tech.kind {
                        TechKind::Sailing => assert!(
                            s.board()
                                .is_coastal_land(s.cities().get(p.capital).unwrap().plot)
                        ),
                        TechKind::BronzeWorking => assert_eq!(p.barbarians_killed, 3),
                        _ => panic!("unexpected boost {tech:?}"),
                    }
                    boosts.push((turn, id, tech.key.clone()));
                }
                for k in p.civic_boosts.iter_ones().filter(|&k| !civics.contains(k)) {
                    let civic = &s.rules().civics[k];
                    match civic.kind {
                        CivicKind::MilitaryTradition => {
                            assert_eq!(actor, id);
                            assert_eq!(s.tribes().iter().filter(|t| t.alive).count() + 1, camps);
                        }
                        CivicKind::EarlyEmpire => assert_eq!(
                            p.cities
                                .iter()
                                .map(|&c| s.cities().get(c).unwrap().population)
                                .sum::<u16>(),
                            6
                        ),
                        CivicKind::Mercenaries => assert_eq!(
                            p.units
                                .iter()
                                .filter_map(|&u| s.units().get(u))
                                .filter(|u| {
                                    let d = s.rules().unit(u.kind);
                                    d.domain == c6_rules::Domain::Land && d.is_combat() && u.hp > 0
                                })
                                .count(),
                            8
                        ),
                        _ => panic!("unexpected boost {civic:?}"),
                    }
                    boosts.push((turn, id, civic.key.clone()));
                }
            }
            if let Some(copy) = &mut replay {
                copy.execute_decision(actor, decision).unwrap();
            }
            for id in [A, B] {
                let score = sim.state().players().get(id).unwrap().ages.era_score;
                assert!(score >= totals[id.index()]);
                totals[id.index()] = score;
            }
            if announced.is_none()
                && let Some(transition_turn) = sim.state().era_transition_turn()
            {
                assert_eq!(transition_turn, sim.state().turn() + 10);
                assert!((41..=61).contains(&transition_turn));
                assert!(announced.replace(transition_turn).is_none());
                assert_eq!(sim.state().era_transition_turn(), announced);
                replay = Some(reload(sim.state()));
            }
            if transitions.is_empty() && sim.state().world_era() == Era::Classical {
                for player in [A, B] {
                    let age = sim.state().players().get(player).unwrap().ages.age;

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
            }
            for player in [A, B] {
                let dedication = Dedication::FreeInquiry;
                if choices.contains(&player)
                    || !sim
                        .state()
                        .players()
                        .get(player)
                        .unwrap()
                        .ages
                        .dedications
                        .contains(dedication as usize)
                {
                    continue;
                }
                assert_eq!(transitions, [A, B]);
                assert!(dedication.offered(Era::Classical));
                assert_eq!(dedication, Dedication::FreeInquiry);
                assert_eq!(sim.state().turn(), 61);
                choices.push(player);
            }
        }
        assert!(driver.sim.state() == sim.state());
        if choices.len() == 2 {
            break;
        }
    }
    assert_eq!(choices, [A, B]);
    assert!(replay.unwrap().state() == sim.state());
    assert_eq!(announced, Some(61));
    assert_eq!(
        boosts,
        [
            (1, A, "sailing".to_owned()),
            (14, B, "military_tradition".to_owned()),
            (36, B, "early_empire".to_owned()),
            (40, B, "bronze_working".to_owned()),
            (47, B, "mercenaries".to_owned()),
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
    let plot = lifecycle::can_found_city(w.state(), A, settler).unwrap();
    lifecycle::apply_found_city(&mut w, A, settler, plot, String::new());
    w.set_turn(60);
    w.set_active_player(seat);
    w.schedule_era_transition(61);
    w.set_era_score(A, 10);
    w.set_era_score(B, 31);
    w.set_civics(A, r.civic(CivicKind::PoliticalPhilosophy).prereqs);
    w.grant_civic(A, CivicKind::CodeOfLaws);
    w.set_current_civic(A, Some(CivicKind::PoliticalPhilosophy));
    w.set_culture_overflow(A, 100_000);
    let mut sim = reload(&state);
    sim.execute(seat, Command::EndTurn).unwrap();

    let qin = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(qin.player().ages.age, Age::Golden);
    assert_eq!(
        c6_sim::progression::ages::thresholds_at_speed(qin.player(), qin.game_speed()),
        (50, 64)
    );
    assert!(!qin.available_policies().contains(&card));
    let rome = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        c6_sim::progression::ages::thresholds_at_speed(rome.player(), rome.game_speed()),
        (19, 33)
    );
    assert!(rome.available_policies().contains(&card));
    assert!(
        sim.rules()
            .governments
            .iter()
            .filter(|g| {
                c6_sim::progression::can_adopt_government(sim.state(), A, g.kind).is_ok()
            })
            .any(|g| g.kind == GovernmentKind::Autocracy)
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
    sim.execute(A, government).unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 15);

    sim.execute(A, policy.clone()).unwrap();
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(120);
    w.set_active_player(seat);
    w.schedule_era_transition(121);
    w.set_era_score(A, 33);
    let mut sim = reload(&s);
    sim.execute(seat, Command::EndTurn).unwrap();

    assert!(sim.state().congress().agenda.is_empty());
    let p = sim.state().players().get(A).unwrap();
    assert!(!p.has_policy(card));
    assert_eq!(p.ages.dedication_choices, 3);
    assert!(sim.validate(A, &policy).is_err());
    let mut replay = reload(sim.state());
    for dedication in [Dedication::Monumentality, d, Dedication::FreeInquiry] {
        sim.execute(A, choose(dedication)).unwrap();
        replay.execute(A, choose(dedication)).unwrap();
    }
    assert!(sim.validate(A, &choose(d)).is_err());
    assert!(sim.state() == replay.state());

    // Resolve the scheduled session before jumping ahead another era.
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_active_player(seat);
    sim = reload(&state);
    sim.execute(seat, Command::EndTurn).unwrap();
    super::super::congress::finish(&mut sim);

    // Medieval choices are deliberately reversed relative to the catalog.
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(seat);
    w.set_turn(180);
    w.schedule_era_transition(181);
    let mut next = reload(&state);
    next.execute(seat, Command::EndTurn).unwrap();
    let mut direct = Simulator::from_snapshot(state);
    direct.execute(seat, Command::EndTurn).unwrap();
    assert_eq!(next.state(), direct.state());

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
        w.set_congress_next_session(511);
        w.set_active_player(seat);
        w.set_world_era(era);
        w.set_age(A, Age::Golden);
        w.set_era_score(A, 117);
        w.set_dedication(A, Dedication::SkyAndStars);
        w.set_age(B, Age::Dark);
        let mut sim = reload(&s);
        sim.execute(seat, Command::EndTurn).unwrap();
        assert!(sim.state().victory().is_some());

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
    let mut state = Simulator::new_stock(MatchConfig {
        game: c6_sim::GameSettings {
            start_era: Era::Atomic,
            ..Default::default()
        },
        roster: Roster {
            leaders: &LEADERS,
            ..Default::default()
        },
        ..Default::default()
    })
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
