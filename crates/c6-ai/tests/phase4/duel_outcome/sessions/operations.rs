use super::*;
use c6_sim::CongressOrder::*;

fn checkpoint(sim: &mut Simulator, actor: PlayerId, cmd: Command) {
    let mut copy = restore(sim.state());
    let decoded = bincode::deserialize(&bincode::serialize(&cmd).unwrap()).unwrap();
    assert_eq!(
        sim.execute(actor, cmd).unwrap(),
        copy.execute(actor, decoded).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
    *sim = copy;
}

fn view(sim: &Simulator, id: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, id).unwrap()
}

fn modern() -> Simulator {
    let mut s = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Modern);
    w.set_turn(301);
    w.set_gameplay_rng(StockRng::from_seed(96));
    congress::advance(&mut w);
    restore(&s)
}

#[test]
fn private_selection_retargets_existing_votes_and_submission_only_finishes_the_segment() {
    let mut sim = modern();
    let issue = Issue::DiplomaticVictory;
    let a = Resolution {
        target: Target::Player(A),
        support: true,
    };
    let b = Resolution {
        target: Target::Player(B),
        support: false,
    };
    assert_eq!(
        sim.state()
            .congress()
            .delegate(A)
            .cloned()
            .unwrap_or_default()
            .entering_favor,
        100
    );
    checkpoint(&mut sim, A, Command::Congress(IndicateDesire(true)));
    checkpoint(&mut sim, A, Command::Congress(SelectResolution(b)));
    assert!(
        !sim.state()
            .congress()
            .delegate(B)
            .cloned()
            .unwrap_or_default()
            .wants_meeting
    );
    assert!(
        sim.iter_obligations(A)
            .any(|o| o == Obligation::Vote(issue))
    );
    checkpoint(
        &mut sim,
        A,
        Command::Congress(VoteResolution {
            choice: b,
            votes: 3,
        }),
    );
    checkpoint(&mut sim, A, Command::Congress(SelectResolution(a)));
    assert_eq!(view(&sim, A).player().diplomatic_favor, 70);
    checkpoint(
        &mut sim,
        A,
        Command::Congress(VoteResolution {
            choice: a,
            votes: 99,
        }),
    );
    assert_eq!(view(&sim, A).player().diplomatic_favor, 10);
    assert!(sim.execute(A, Command::ForceEndTurn).is_err());
    checkpoint(&mut sim, A, Command::Congress(SubmitTurn));
    assert_eq!(sim.state().active_player(), A);
    assert_eq!(
        sim.state()
            .congress()
            .delegate(A)
            .cloned()
            .unwrap_or_default()
            .completed,
        Some(301)
    );
    checkpoint(&mut sim, A, Command::EndTurn);
    assert_eq!(sim.state().active_player(), B);
    checkpoint(&mut sim, B, Command::Congress(SelectResolution(b)));
    checkpoint(
        &mut sim,
        B,
        Command::Congress(VoteResolution {
            choice: b,
            votes: -2,
        }),
    );
    assert_eq!(view(&sim, B).player().diplomatic_favor, 90);
    checkpoint(&mut sim, B, Command::Congress(SubmitTurn));
    checkpoint(&mut sim, B, Command::EndTurn);
    assert_eq!(sim.state().congress().review.resolutions[2].outcome, a);
    assert!(
        sim.state()
            .congress()
            .delegate(A)
            .cloned()
            .unwrap_or_default()
            .wants_meeting
    );
    assert_eq!(sim.state().turn(), 302);
}

#[test]
fn signed_competition_votes_and_all_manual_ballots_still_require_submit() {
    let mut sim = modern();
    for issue in sim.state().congress().agenda.clone() {
        let target = view(&sim, A).congress_targets(issue)[0];
        let op = match issue {
            Issue::Competition(_) => VoteDiscussion {
                participants: None,
                votes: -2,
            },
            _ => VoteResolution {
                choice: Resolution {
                    target,
                    support: true,
                },
                votes: 1,
            },
        };
        checkpoint(&mut sim, A, Command::Congress(op));
    }
    assert_eq!(sim.obligations(A), vec![Obligation::SubmitCongress]);
    assert_eq!(
        sim.execute(A, Command::EndTurn).unwrap_err(),
        CommandError::PendingObligation(Obligation::SubmitCongress)
    );
    checkpoint(&mut sim, A, Command::Congress(SubmitTurn));
    checkpoint(&mut sim, A, Command::EndTurn);
    checkpoint(
        &mut sim,
        B,
        Command::Congress(VoteDiscussion {
            participants: None,
            votes: 3,
        }),
    );
    checkpoint(&mut sim, B, Command::Congress(SubmitTurn));
    checkpoint(&mut sim, B, Command::EndTurn);
    let fair = sim.state().congress().review.resolutions.last().unwrap();
    assert!(fair.outcome.support);
    assert_eq!(view(&sim, A).player().diplomatic_favor, 100);
}

#[test]
fn selection_fee_and_desire_do_not_create_a_duel_incident() {
    let mut sim = restore(&opening());
    let key = EmergencyKey {
        kind: EmergencyKind::DisasterAid,
        target: A,
    };
    assert!(c6_sim::diplomacy::congress::emergency::can_call(
        sim.state()
    ));
    assert!(
        c6_sim::diplomacy::congress::emergency::proposals(sim.state(), A)
            .next()
            .is_none()
    );
    checkpoint(&mut sim, A, Command::Congress(IndicateDesire(true)));
    checkpoint(&mut sim, A, Command::Congress(Consider));
    checkpoint(&mut sim, A, Command::Congress(SelectDiscussion(key)));
    assert_eq!(view(&sim, A).player().diplomatic_favor, 70);
    assert_eq!(
        sim.state()
            .congress()
            .delegate(A)
            .cloned()
            .unwrap_or_default()
            .considered,
        Some(120)
    );
    assert_eq!(
        sim.state()
            .congress()
            .delegate(B)
            .cloned()
            .unwrap_or_default()
            .considered,
        None
    );
    let mut sim = boundary(sim.snapshot(), 121);
    assert!(!sim.state().congress().agenda.is_empty());
    vote_all(&mut sim);
    assert_eq!(sim.state().congress().last_special_session, None);
    assert_eq!(sim.state().congress().review.last_regular, Some(121));
    assert!(sim.state().congress().proposals.is_empty());
}

#[test]
fn selections_stay_out_of_the_tally_and_remain_editable_until_the_segment_ends() {
    let mut sim = modern();
    let issue = Issue::DiplomaticVictory;
    let choices: Vec<_> = c6_sim::diplomacy::congress::selections(sim.state(), A, issue)
        .into_iter()
        .flat_map(|target| [true, false].map(|support| Resolution { target, support }))
        .collect();
    assert_eq!(choices.len(), 4);
    for choice in choices.iter().copied() {
        checkpoint(&mut sim, A, Command::Congress(SelectResolution(choice)));
        let c = sim.state().congress();
        assert_eq!(c.selections, [(A, choice)]);
        assert!(c.ballots.is_empty());
    }
    let choice = choices[0];
    checkpoint(
        &mut sim,
        A,
        Command::Congress(VoteResolution { choice, votes: 2 }),
    );
    assert!(sim.state().congress().selections.is_empty());
    assert_eq!(
        c6_sim::diplomacy::congress::selections(sim.state(), A, issue)
            .into_iter()
            .flat_map(|target| [true, false].map(|support| Resolution { target, support }))
            .count(),
        4
    );
    checkpoint(&mut sim, A, Command::Congress(SelectResolution(choices[3])));
    assert_eq!(
        sim.state().congress().ballot(A, issue),
        Some(Vote {
            choice: choices[3],
            votes: 2
        })
    );
    checkpoint(
        &mut sim,
        A,
        Command::Congress(VoteResolution { choice, votes: 0 }),
    );
    assert_eq!(sim.state().congress().selections, [(A, choice)]);
    assert!(sim.state().congress().ballots.is_empty());
    for id in [A, B] {
        checkpoint(&mut sim, id, Command::Congress(SubmitTurn));
        checkpoint(&mut sim, id, Command::EndTurn);
    }
    assert!(sim.state().congress().selections.is_empty());
}

#[path = "cycle.rs"]
mod cycle;
