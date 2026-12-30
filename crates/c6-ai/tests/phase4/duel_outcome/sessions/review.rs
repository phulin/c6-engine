//! Congress review and activation boundaries on the stock two-major map.
use super::*;
use c6_sim::state::congress::{Competition, Entrant, Tier};

#[test]
fn decisions_are_sealed_then_move_to_the_previous_vote_of_each_type() {
    let mut s = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Modern);
    w.set_turn(301);
    *w.gameplay_rng() = StockRng::from_seed(96);
    congress::advance(&mut w, &mut vec![]);
    let mut sim = restore(&s);
    let fair = Target::Competition(Kind::WorldsFair);
    for actor in [A, B] {
        for issue in sim.state().congress().agenda.clone() {
            let view = PlayerView::from_simulator(&sim, actor).unwrap();
            assert!(view.congress_review().next().is_none());
            assert!(view.previous_resolution(issue).is_none());
            assert_eq!(view.turns_until_congress(), 0);
            let target = view.congress_targets(issue)[0];
            let vote = Vote {
                choice: Resolution {
                    target,
                    support: actor == A || target != fair,
                },
                votes: if target == fair { 2 } else { 1 },
            };
            sim.execute(actor, Command::Vote(vote)).unwrap();
            sim = restore(sim.state());
        }
    }
    let view = PlayerView::from_simulator(&sim, B).unwrap();
    let review: Vec<_> = view.congress_review().collect();
    assert_eq!(review.len(), 4);
    assert_eq!(review[3].totals(), (2, 2));
    assert_eq!(
        review[3].outcome,
        Resolution {
            target: fair,
            support: false
        }
    );
    assert_eq!(review[2].outcome.target, Target::Player(A));
    assert_eq!(review[2].totals(), (2, 0));
    assert_eq!(review[2].selections[0].0, Some(A));
    assert_eq!(review[2].selections[1].0, Some(B));
    assert_eq!(view.active_discussions().count(), 0);
    assert_eq!(view.diplomatic_victory_progress(), Some((3, 20)));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(302);
    let next = restore(&s);
    assert_eq!(
        PlayerView::from_simulator(&next, A)
            .unwrap()
            .turns_until_congress(),
        29
    );
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Atomic);
    w.set_turn(331);
    congress::advance(&mut w, &mut vec![]);
    let mut sim = restore(&s);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.congress_review().next().is_none());
    assert_eq!(
        v.previous_resolution(Issue::DiplomaticVictory).as_ref(),
        Some(&review[2])
    );
    assert!(v.previous_resolution(fair.issue()).is_none());
    vote_all(&mut sim);
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    let new: Vec<_> = v.congress_review().collect();
    assert_eq!(new[2].turn, 331);
    assert!(!new[2].outcome.support);
    assert_eq!(v.active_discussions().collect::<Vec<_>>(), [new[3].clone()]);
    assert_eq!(
        v.previous_resolution(Issue::DiplomaticVictory).unwrap(),
        review[2]
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(361);
    congress::advance(&mut w, &mut vec![]);
    let sim = restore(&s);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.previous_resolution(Issue::DiplomaticVictory).unwrap(),
        new[2]
    );
    // Sovereignty did not recur in the second meeting.
    assert_eq!(
        v.previous_resolution(Issue::Sovereignty).unwrap(),
        review[0]
    );
}

#[test]
fn simultaneous_project_contests_pay_in_creation_order_before_the_final_vote() {
    let mut s = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Future);
    w.set_turn(500);
    w.player_mut(A).unwrap().set_diplomatic_victory_points(18);
    w.edit_congress(|c| {
        c.next_session = 501;
        for kind in [Kind::SpaceStation, Kind::WorldGames] {
            c.competitions.push(Competition {
                kind,
                start: 471,
                end: 501,
                stage: Stage::Active,
                entrants: vec![
                    Entrant {
                        player: A,
                        score: 0,
                    },
                    Entrant {
                        player: B,
                        score: 0,
                    },
                ],
            });
        }
    });
    let (r, _) = stock_rules();
    for (kind, amount, actors) in [
        (Kind::SpaceStation, 30, &[A, B][..]),
        (Kind::WorldGames, 50, &[A][..]),
    ] {
        let project = r
            .projects
            .iter()
            .find(|p| p.competition == Some((kind, amount)))
            .unwrap();
        for &actor in actors {
            let city = capital(w.state(), actor);
            economy::complete_item(r, &mut w, city, ProductionItem::Project(project.kind));
            assert_eq!(
                w.state().congress().competition(kind).unwrap().score(actor),
                Some(amount)
            );
        }
    }
    let last = w
        .state()
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    w.set_active_player(last);
    let mut sim = restore(&s);
    let report = sim.execute(last, Command::EndTurn).unwrap();
    let completed: Vec<_> = report
        .events
        .iter()
        .filter_map(|e| match e {
            GameEvent::CompetitionCompleted(k) => Some(*k),
            _ => None,
        })
        .collect();
    assert_eq!(completed, [Kind::SpaceStation, Kind::WorldGames]);
    assert!(sim.state().victory().is_none());
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let contests: Vec<_> = v.competitions().collect();
    assert_eq!(contests[0].tier(A), Some(Tier::First));
    assert_eq!(contests[0].tier(B), Some(Tier::First));
    assert_eq!(contests[1].tier(B), None);
    assert_eq!(v.diplomatic_victory_progress(), Some((20, 20)));
    assert_eq!(points(&sim, B), 1);
    assert_eq!(v.player().competition_rewards.space_production, 40);
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .player()
            .competition_rewards
            .space_production,
        20
    );
    let mut sim = restore(sim.state());
    // Qin wins each ordinary item. Both delegates vote against Rome.
    for actor in [A, B] {
        for issue in sim.state().congress().agenda.clone() {
            let target = congress::choices(r, sim.state(), actor, issue)[0];
            let support = actor == B && issue != Issue::DiplomaticVictory;
            sim.execute(
                actor,
                Command::Vote(Vote {
                    choice: Resolution { target, support },
                    votes: if actor == A { 1 } else { 2 },
                }),
            )
            .unwrap();
        }
    }
    assert_eq!(points(&sim, A), 19);
    assert_eq!(sim.state().victory().unwrap().kind, VictoryKind::Score);
    let sim = restore(sim.state());
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.diplomatic_victory_progress(), Some((19, 20)));
    assert_eq!(v.congress_review().nth(2).unwrap().totals(), (0, 3));
}

#[test]
fn unmet_delegates_have_anonymous_votes_and_negative_points_display_as_zero() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Modern);
    w.set_turn(300);
    w.edit_congress(|c| {
        c.next_session = 330;
        c.agenda.push(Issue::DiplomaticVictory);
    });
    let mut sim = restore(&s);
    for actor in [A, B] {
        sim.execute(actor, ballot(Target::Player(actor), false))
            .unwrap();
    }
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(points(&sim, A), -1);
    assert_eq!(view.diplomatic_victory_progress(), Some((0, 20)));
    let row = view.congress_review().next().unwrap();
    assert_eq!(row.selections[1].0, None);
    assert_eq!(row.totals(), (0, 2));
    let mut s = sim.snapshot();
    s.world_mut(&mut context).set_met(A, B);
    let sim = restore(&s);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.congress_review().next().unwrap().selections[1].0,
        Some(B)
    );
}
