//! Boundary positions built from the README Duel. No driver policy is involved.
#[path = "duel_outcome/congress_duel.rs"]
mod congress_duel;
#[path = "duel_outcome/score.rs"]
mod score;
#[path = "duel_outcome/sessions.rs"]
mod sessions;
use super::*;
use c6_rules::{CityState, Era, Leader};
use c6_sim::state::{
    Phase, Victory, VictoryKind,
    congress::{Issue, Resolution, Target, Vote},
};
use c6_sim::{MatchConfig, diplomacy::congress};

fn duel() -> GameState {
    let sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let s = sim.state();
    assert_eq!(s.end_turn(), Some(501));
    assert_eq!(s.victory_options(), Default::default());
    let minors: Vec<_> = s
        .players()
        .iter()
        .filter_map(|(_, p)| p.city_state)
        .collect();
    assert_eq!(minors, [CityState::Ayutthaya, CityState::Zanzibar]);
    sim.snapshot()
}

fn restore(s: &GameState) -> Simulator {
    let bytes = bincode::serialize(s).unwrap();
    Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap()).with_runtime_verification(true)
}

fn ballot(target: Target, support: bool) -> Command {
    Command::Vote(Vote {
        choice: Resolution { target, support },
        votes: 1,
    })
}

fn points(sim: &Simulator, id: PlayerId) -> i32 {
    PlayerView::from_simulator(sim, id)
        .unwrap()
        .player()
        .diplomatic_victory_points
}

#[test]
fn qin_wins_on_activation_after_the_modern_congress() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    w.set_world_era(Era::Modern);
    w.congress_mut().next_session = 331;
    w.set_turn(330);
    let mut events = vec![];
    congress::advance(&mut w);
    events.extend(w.runtime_mut().take_notices());
    assert!(events.is_empty());
    w.set_turn(331);
    congress::advance(&mut w);
    events.extend(w.runtime_mut().take_notices());

    let c = w.state().congress();
    assert_eq!(c.next_session, 361);
    assert_eq!(c.agenda[2], Issue::DiplomaticVictory);
    w.player_mut(B).unwrap().diplomatic_victory_points = 15;
    let mut sim = restore(&s);
    for actor in [A, B] {
        let agenda = sim.state().congress().agenda.clone();
        for issue in agenda {
            let target = match issue {
                Issue::DiplomaticVictory => Target::Player(B),
                _ => congress::choices(sim.rules(), sim.state(), actor, issue)[0],
            };
            sim.trace_decision(actor, ballot(target, true)).unwrap();
            assert!(sim.state().victory().is_none());
        }
    }
    // Both agree on three resolutions. Qin receives two additional points.
    assert_eq!([points(&sim, A), points(&sim, B)], [3, 20]);
    assert_eq!(sim.state().active_player(), A);
    let mut sim = restore(sim.state());
    let events = sim.trace_decision(A, Command::EndTurn).unwrap();
    let won = Victory {
        winner: B,
        kind: VictoryKind::Diplomacy,
        turn: 331,
    };
    assert_eq!(sim.state().victory(), Some(won));
    assert_eq!(sim.state().phase(), Phase::Finished);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, c6_sim::Observation::VictoryAchieved { .. }))
            .count(),
        1
    );
    let mut sim = restore(sim.state());
    let before = sim.snapshot();
    for id in [A, B, C] {
        assert!(sim.obligations(id).is_empty());
        assert_eq!(
            sim.trace_decision(id, Command::EndTurn),
            Err(CommandError::GameFinished)
        );
    }
    assert_eq!(
        sim.trace_decision(C, Command::OneMoreTurn),
        Err(CommandError::GameFinished)
    );
    assert_eq!(&before, sim.state());
    sim.trace_decision(A, Command::OneMoreTurn).unwrap();
    let events = sim.trace_decision(B, Command::EndTurn).unwrap();
    assert_eq!(sim.state().victory(), Some(won));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, c6_sim::Observation::VictoryAchieved { .. }))
    );
}

#[test]
fn negative_resolution_precedes_agreement_and_survives_recovery() {
    let mut s = duel();
    for (turn, support, expected) in [(300, false, -1), (330, true, 2)] {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_met(A, B);
        w.set_world_era(Era::Modern);
        w.set_turn(turn);
        w.congress_mut().agenda = vec![Issue::DiplomaticVictory];
        let mut sim = restore(&s);
        let baseline = sim.state().players().get(B).unwrap().ages.era_score;
        for actor in [A, B] {
            sim.trace_decision(actor, ballot(Target::Player(B), support))
                .unwrap();
        }
        s = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        assert_eq!(points(&restore(&s), B), expected);
        assert_eq!(
            s.players().get(B).unwrap().ages.era_score,
            baseline + if support { 2 } else { 0 }
        );
    }
}

#[test]
fn crossing_twenty_during_tally_does_not_beat_the_later_penalty() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    w.set_world_era(Era::Modern);
    w.set_turn(331);
    w.player_mut(A).unwrap().diplomatic_victory_points = 18;
    let targets = [Target::Trade(A), Target::Borders(B), Target::Player(A)];
    w.congress_mut().agenda = targets.map(Target::issue).to_vec();
    let mut sim = restore(&s);
    for actor in [A, B] {
        for target in targets {
            sim.trace_decision(actor, ballot(target, target != Target::Player(A)))
                .unwrap();
        }
    }
    assert_eq!(points(&sim, A), 19);
    assert!(sim.state().victory().is_none());
}

#[test]
fn last_round_scores_live_majors_before_income_and_resolves_simultaneous_claims() {
    let base = duel();
    for (ahead, diplomacy, winner, kind) in [
        (false, false, A, VictoryKind::Score),
        (true, false, B, VictoryKind::Score),
        (false, true, A, VictoryKind::Score),
        (true, true, A, VictoryKind::Diplomacy),
    ] {
        let mut s = base.clone();
        let last = s
            .players()
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::Barbarian)
            .unwrap()
            .0;
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(500);
        w.set_active_player(last);
        for id in [A, B] {
            let p = w.player_mut(id).unwrap();
            p.ages.era_score = 10;
            p.save_score(500, if id == A { 0 } else { 99 });
        }
        w.player_mut(C).unwrap().ages.era_score = 1000;
        if ahead {
            w.player_mut(B)
                .unwrap()
                .techs
                .insert(c6_core::TechKind::Archery.index());
        }
        if diplomacy {
            w.player_mut(A).unwrap().diplomatic_victory_points = 20;
        }
        let mut sim = restore(&s);
        assert!(!sim.state().reached_turn_limit());
        assert_eq!(lifecycle::victory_score(sim.rules(), sim.state(), A), 0);
        sim.trace_decision(last, Command::EndTurn).unwrap();
        assert_eq!(
            sim.state().victory(),
            Some(Victory {
                winner,
                kind,
                turn: 501
            })
        );
        assert_eq!(sim.state().players().get(A).unwrap().score_turn, Some(501));
        assert_eq!(sim.state().players().get(B).unwrap().score_turn, Some(500));
        assert_eq!(
            lifecycle::victory_score(sim.rules(), sim.state(), B),
            if ahead { 12 } else { 10 }
        );
    }
}

#[test]
fn first_acquisition_counts_as_a_city_even_before_settling() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let (settler, plot) = w
        .state()
        .units()
        .iter()
        .find_map(|(id, u)| {
            (u.owner == B && u.kind == c6_core::UnitKind::Settler).then_some((id, u.plot))
        })
        .unwrap();
    let city = lifecycle::apply_found_city(&mut w, B, settler, plot, "Capital".into());
    assert!(lifecycle::evaluate_victory(w.state()).is_none());
    w.transfer_city(city, C);
    assert_eq!(lifecycle::reconcile_defeats(&mut w), [B]);
    assert!(lifecycle::evaluate_victory(w.state()).is_none());
    w.transfer_city(city, A);
    let last = w
        .state()
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    w.set_active_player(last);
    let minor_units = w.state().players().get(C).unwrap().units.clone();
    assert_eq!(lifecycle::reconcile_defeats(&mut w), [C]);
    assert!(minor_units.iter().all(|&id| s.units().get(id).is_none()));
    let mut sim = restore(&s);
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .original_capital
            .is_none()
    );
    let result = lifecycle::evaluate_victory(sim.state()).unwrap();
    assert_eq!((result.winner, result.kind), (A, VictoryKind::Domination));
    sim.trace_decision(last, Command::EndTurn).unwrap();
    assert_eq!(sim.state().victory(), Some(result));
    assert_eq!(
        sim.validate(B, &Command::OneMoreTurn),
        Err(CommandError::GameFinished)
    );
}

#[path = "duel_outcome/congress_terms.rs"]
mod congress_terms;
