//! Checkpoints after the two real first contacts. Move the calendar to
//! specific deadlines without playing intervening empire turns.
use super::*;
use c6_core::BuildingKind;
use c6_rules::{Age, Alliance, CompetitionKind, Difficulty, Era};
use c6_sim::WorldMut;
use c6_sim::state::{
    congress::{Competition, Entrant, Resolution, Stage, Vote},
    diplomacy::{Deal, Payment, Terms},
    quests::Assignment,
};
use c6_sim::{
    GameEvent, Obligation, ReligionOrder, progression::great_people::settle_great_people,
};

fn replay(sim: &mut Simulator, cmd: Command) -> Vec<GameEvent> {
    let actor = sim.state().active_player();
    let mut copy = restore(sim.state());
    let report = sim.execute(actor, cmd.clone()).unwrap();
    assert_eq!(copy.execute(actor, cmd).unwrap(), report);
    assert_eq!(copy.state(), sim.state());
    report.events
}

fn rollover(sim: &mut Simulator) -> Vec<GameEvent> {
    until(sim, ZANZIBAR);
    let before = sim.state().turn();
    for _ in 0..3 {
        let events = replay(sim, Command::EndTurn);
        if sim.state().turn() != before {
            assert_eq!(sim.state().turn(), before + 1);
            assert_eq!(sim.state().active_player(), ROME);
            return events;
        }
    }
    panic!("roster did not wrap")
}

fn vote(sim: &mut Simulator) -> Vec<GameEvent> {
    let mut events = vec![];
    for _ in 0..8 {
        if sim.state().congress().agenda.is_empty() {
            break;
        }
        let v = view(sim, sim.state().active_player());
        let Some(Obligation::Vote(issue)) = v.iter_obligations().next() else {
            panic!()
        };
        let target = v.congress_targets(issue)[0];
        events.extend(replay(
            sim,
            Command::Vote(Vote {
                choice: Resolution {
                    target,
                    support: true,
                },
                votes: 1,
            }),
        ));
    }
    assert!(sim.state().congress().agenda.is_empty());
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, GameEvent::TurnStarted { player: ROME, .. }))
            .count(),
        1
    );
    events
}

fn classical(w: &mut WorldMut<'_>) {
    w.set_turn(61);
    w.set_world_era(Era::Classical);
    w.set_turn(120);
    w.schedule_era_transition(121);
    w.set_met(ROME, QIN);
}

pub(super) fn assign(w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId, objective: Quest) {
    w.set_met(actor, minor);
    {
        let context = w.quests_mut();
        if let Some(q) = context
            .active()
            .iter()
            .find(|q| q.for_pair(actor, minor))
            .copied()
        {
            context.finish(q, false);
        }
        context.assign(Assignment {
            actor,
            minor,
            objective,
        });
    };
}

fn passed_claim() -> Simulator {
    let sim = opening();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    classical(&mut w);
    for actor in [ROME, QIN] {
        w.player_mut(actor)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Prince));
    }
    // The rival keeps an unfulfilled objective through the rollover.
    assign(&mut w, QIN, ZANZIBAR, Quest::Recruit(Scientist));
    for minor in [AYUTTHAYA, ZANZIBAR] {
        assign(&mut w, ROME, minor, Quest::Recruit(Scientist));
        let sent = w.state().diplomacy().get(ROME, minor).envoys_sent;
        w.add_envoys(ROME, minor, 2 - sent);
    }
    let golden = view(&sim, ROME).era_thresholds().1;
    w.edit_age(ROME, |ages| ages.era_score = golden - 5);
    w.change_person_points(ROME, Scientist, 4800);
    w.change_person_points(QIN, Scientist, 5900);
    w.add_city_building(view(&sim, QIN).player().capital, BuildingKind::Library);
    settle_great_people(&mut w, QIN);
    let mut sim = restore(&s);
    let person = s.great_people().offer(Scientist).unwrap().person;
    replay(&mut sim, Command::GreatPerson(Order::Pass(person)));
    assert_eq!(
        sim.state()
            .great_people()
            .offer(Scientist)
            .unwrap()
            .claimant,
        Some(ROME)
    );
    sim
}

#[test]
fn inherited_wars_cancel_the_rivals_quests_before_the_era_draw() {
    let mut sim = passed_claim();
    replay(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: ROME }),
    );
    let events = rollover(&mut sim);
    let first_age = events
        .iter()
        .position(|e| matches!(e, GameEvent::AgeStarted { .. }))
        .unwrap();
    for minor in [AYUTTHAYA, ZANZIBAR] {
        assert!(events[..first_age].contains(&GameEvent::WarDeclared {
            aggressor: minor,
            target: QIN
        }));
        let v = view(&sim, QIN);
        assert!(v.is_at_war(minor));
        assert_eq!(v.city_state_quest(minor), None);
        assert_eq!(sim.state().quests().previous(QIN, minor), None);
        assert!(view(&sim, ROME).city_state_quest(minor).is_some());
    }
}

#[test]
fn passed_claim_completes_both_assignments_before_medieval_refresh_and_vote() {
    let mut sim = passed_claim();
    let person = sim.state().great_people().offer(Scientist).unwrap().person;
    let golden = view(&sim, ROME).era_thresholds().1;
    let favor = view(&sim, ROME).player().diplomatic_favor;
    let events = rollover(&mut sim);
    let awards = events
        .iter()
        .filter_map(|e| match e {
            GameEvent::EraScoreAwarded {
                player: ROME,
                points,
                ..
            } => Some(*points),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(awards, [2, 2, 1]);
    let age = events
        .iter()
        .position(|e| {
            matches!(
                e,
                GameEvent::AgeStarted {
                    player: ROME,
                    age: Age::Golden,
                    ..
                }
            )
        })
        .unwrap();
    assert!(
        events[..age]
            .iter()
            .filter(|e| matches!(e, GameEvent::EraScoreAwarded { player: ROME, .. }))
            .count()
            == 3
    );
    assert!(events[age..].contains(&GameEvent::CongressOpened));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GameEvent::TurnStarted { .. }))
    );
    let unit = sim
        .state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1;
    let v = view(&sim, ROME);
    assert_eq!(v.great_person_identity(unit), Some(person));
    assert_eq!(v.player().ages.era_start_score, golden);
    assert_eq!(v.player().diplomatic_favor, favor + 2);
    assert_eq!(v.player().gp_points[Scientist as usize], 0);
    assert!(!sim.state().quests().needs_cleanup());
    for minor in [AYUTTHAYA, ZANZIBAR] {
        assert_eq!(
            sim.state().quests().previous(ROME, minor),
            Some(Quest::Recruit(Scientist))
        );
        assert_eq!(v.effective_envoys(minor), Some(3));
        assert_eq!(v.receives_suzerain_bonus(minor), Some(true));
        assert!(!matches!(
            v.city_state_quest(minor),
            None | Some(Quest::Recruit(_))
        ));
    }
    let rival = view(&sim, QIN);
    assert_eq!(
        rival.city_state_quest(ZANZIBAR),
        Some(Quest::Recruit(Scientist))
    );
    assert_eq!(rival.effective_envoys(ZANZIBAR), Some(1));
    assert_eq!(rival.receives_suzerain_bonus(ZANZIBAR), Some(false));
    let assignments = sim.state().quests().clone();
    vote(&mut sim);
    assert_eq!(sim.state().quests(), &assignments);
    assert_eq!(sim.state().great_people().past.len(), 1);
}

#[test]
fn late_alliance_quest_waits_for_cleanup_and_trade_waits_for_tax() {
    let sim = opening();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    classical(&mut w);
    let chemistry = c6_core::TechKind::Chemistry;
    assign(&mut w, ROME, AYUTTHAYA, Quest::Eureka(chemistry));
    w.add_deal(Deal {
        from: ROME,
        to: QIN,
        active: true,
        expires: 120,
        terms: Terms {
            alliance: Some(Alliance::Military),
            ..Default::default()
        },
    });
    w.set_alliance_points(ROME, QIN, 316);
    w.add_deal(Deal {
        from: QIN,
        to: ROME,
        active: true,
        expires: 121,
        terms: Terms {
            give: Payment {
                gold_per_turn: 2,
                ..Default::default()
            },
            ..Default::default()
        },
    });
    w.set_pantheon_founder(Some(QIN));
    w.player_mut(ROME)
        .unwrap()
        .set_faith_precise(2500 * CENT + TICK);
    w.player_mut(QIN).unwrap().set_faith(5000);
    let mut sim = restore(&state);
    let events = rollover(&mut sim);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, GameEvent::DealChanged { from: ROME, .. }))
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GameEvent::DealChanged { from: QIN, .. }))
    );
    assert!(sim.state().quests().needs_cleanup());
    assert_eq!(sim.state().quests().previous(ROME, AYUTTHAYA), None);
    assert_eq!(view(&sim, ROME).effective_envoys(AYUTTHAYA), Some(2));
    assert!(view(&sim, ROME).city_state_quest(AYUTTHAYA).is_some());
    for (id, other) in [(ROME, QIN), (QIN, ROME)] {
        let v = view(&sim, id);
        assert!(v.player().tech_boosts.contains(chemistry.index()));
        assert_eq!(v.relation(other).unwrap().alliance_points, 320);
        assert!(!v.relation(other).unwrap().friendship);
        assert_eq!(v.iter_deals().count(), 1);
        assert_eq!(v.pantheon_cost(), 2500);
        assert_eq!(v.available_pantheons().is_empty(), id == QIN);
    }
    let events = vote(&mut sim);
    let start = events
        .iter()
        .position(|e| matches!(e, GameEvent::TurnStarted { player: ROME, .. }))
        .unwrap();
    assert!(
        events[start..]
            .iter()
            .any(|e| matches!(e, GameEvent::DealChanged { from: QIN, .. }))
    );
    for actor in [ROME, QIN] {
        assert_eq!(view(&sim, actor).iter_deals().count(), 0);
    }
    let faith = view(&sim, ROME).player().faith_precise();
    assert!(faith > 2500 * CENT + TICK);
    let belief = c6_core::BeliefId::FertilityRites;
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::FoundPantheon { belief }),
    );
    assert_eq!(
        view(&sim, ROME).player().faith_precise(),
        faith - 2500 * CENT
    );
    assert_eq!(
        view(&sim, ROME).player().ages.era_score,
        view(&sim, ROME).player().ages.era_start_score + 2
    );
    rollover(&mut sim);
    assert_eq!(
        sim.state().quests().previous(ROME, AYUTTHAYA),
        Some(Quest::Eureka(chemistry))
    );
    assert!(!view(&sim, QIN).available_pantheons().contains(&belief));
    assert!(!view(&sim, QIN).available_pantheons().is_empty());
}

#[test]
fn worlds_fair_closes_before_the_new_era_ballot_and_ignores_activation_points() {
    let sim = opening();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(251);
    w.set_world_era(Era::Modern);
    w.set_turn(300);
    w.schedule_era_transition(301);
    w.set_met(ROME, QIN);
    w.add_city_building(view(&sim, ROME).player().capital, BuildingKind::Library);
    let kind = CompetitionKind::WorldsFair;
    {
        let c = w.congress_mut();
        c.next_session = 301;
        c.competitions.push(Competition {
            kind,
            stage: Stage::Active,
            start: 271,
            end: 301,
            entrants: vec![
                Entrant {
                    player: ROME,
                    score: 8,
                },
                Entrant {
                    player: QIN,
                    score: 9,
                },
            ],
        });
    };
    let mut sim = restore(&state);
    let events = rollover(&mut sim);
    let end = events
        .iter()
        .position(|e| *e == GameEvent::CompetitionCompleted(kind))
        .unwrap();
    assert!(events[..end].iter().any(|e| matches!(
        e,
        GameEvent::AgeStarted {
            era: Era::Atomic,
            ..
        }
    )));
    assert!(events[end..].contains(&GameEvent::CongressOpened));
    for id in [ROME, QIN] {
        let v = view(&sim, id);
        let fair = v.competitions().find(|c| c.kind == kind).unwrap();
        assert_eq!((fair.end, fair.stage), (300, Stage::Completed));
        assert_eq!(
            v.player().competition_rewards.free_points,
            if id == QIN { 100 } else { 0 }
        );
        assert_eq!(v.player().diplomatic_victory_points, i32::from(id == QIN));
    }
    vote(&mut sim);
    assert_eq!(view(&sim, ROME).player().gp_earned[Scientist as usize], 100);
    assert_eq!(
        sim.state()
            .congress()
            .competition(kind)
            .unwrap()
            .score(ROME),
        Some(8)
    );
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_turn(359);
    let mut sim = restore(&state);
    let events = rollover(&mut sim);
    assert!(!events.contains(&GameEvent::CompetitionCompleted(kind)));
    for id in [ROME, QIN] {
        assert!(!view(&sim, id).competitions().any(|e| e.kind == kind));
    }
}

#[path = "return_levy.rs"]
mod return_levy;
