use super::*;
use c6_ai::{MatchRunner, MatchSnapshot};
use c6_core::ProjectKind;
use c6_sim::state::congress::{Competition, Entrant, Standing, standings};

fn resume(sim: Simulator) -> Simulator {
    let runner = MatchRunner::new(sim, vec![]);
    let bytes = bincode::serialize(&runner.snapshot()).unwrap();
    let checkpoint: MatchSnapshot = bincode::deserialize(&bytes).unwrap();
    let replay = MatchRunner::from_snapshot(checkpoint, vec![]);
    assert_eq!(runner.snapshot(), replay.snapshot());
    replay.sim
}

fn vote(sim: &mut Simulator, actor: PlayerId, issue: Issue, support: bool, votes: u16) {
    let view = PlayerView::from_simulator(sim, actor).unwrap();
    let choices: Vec<_> = view.iter_congress_votes(issue).collect();
    for &v in &choices {
        assert!(sim.validate(actor, &Command::Vote(v)).is_ok());
    }
    let v = choices
        .into_iter()
        .find(|v| v.choice.support == support && v.votes == votes)
        .unwrap();
    sim.execute(actor, Command::Vote(v)).unwrap();
    assert!(
        PlayerView::from_simulator(sim, actor)
            .unwrap()
            .iter_congress_votes(issue)
            .next()
            .is_none()
    );
}

fn games() -> Simulator {
    let mut state = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_world_era(Era::Atomic);
    w.set_turn(331);
    congress::advance(&mut w);
    restore(&state)
}

fn athletes(sim: &Simulator) -> ProductionItem {
    ProductionItem::Project(
        sim.rules()
            .projects
            .iter()
            .find(|p| p.competition == Some((Kind::WorldGames, 50)))
            .unwrap()
            .kind,
    )
}

fn games_vote(a: (bool, u16), b: (bool, u16)) -> Simulator {
    let mut sim = games();
    let issue = Issue::Competition(Kind::WorldGames);
    let agenda = sim.state().congress().agenda.clone();
    assert_eq!(agenda.last(), Some(&issue));
    for (actor, (support, n)) in [(A, a), (B, b)] {
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        assert!(view.competitions().next().is_none());
        assert_eq!(view.iter_congress_votes(issue).count(), 10);
        vote(&mut sim, actor, issue, support, n);
        sim = resume(sim);
        assert!(sim.execute(actor, Command::EndTurn).is_err());
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        let cap = view
            .iter_congress_votes(Issue::DiplomaticVictory)
            .map(|v| v.votes)
            .max();
        assert_eq!(
            cap,
            Some(match n {
                5 => 1,
                4 => 3,
                3 => 4,
                _ => 5,
            })
        );
        for &other in &agenda[..agenda.len() - 1] {
            vote(&mut sim, actor, other, true, 1);
        }
    }
    resume(sim)
}

#[test]
fn games_split_ballots_refund_the_loser_and_only_unlock_the_supporters_project() {
    for (a, b, winner) in [
        ((true, 5), (false, 4), Some(A)),
        ((false, 3), (true, 4), Some(B)),
        ((true, 3), (false, 3), None),
    ] {
        let sim = games_vote(a, b);
        let item = athletes(&sim);
        let kind = Kind::WorldGames;
        let event = sim.state().congress().competition(kind).unwrap();
        assert_eq!(
            event.stage,
            if winner.is_some() {
                Stage::Approved
            } else {
                Stage::Rejected
            }
        );
        for (id, (yes, n)) in [(A, a), (B, b)] {
            let v = PlayerView::from_simulator(&sim, id).unwrap();
            assert_eq!(v.competitions().count(), usize::from(winner.is_some()));
            assert!(!v.iter_city_projects(v.player().capital).any(|i| i == item));
            let cost = if yes == winner.is_some() {
                5 * i32::from(n) * i32::from(n - 1)
            } else {
                0
            };
            assert_eq!(v.player().diplomatic_favor, 100 - cost);
        }
        let mut sim = boundary(sim.snapshot(), 332);
        for id in [A, B] {
            let mut state = sim.snapshot();
            state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .set_active_player(id);
            sim = resume(restore(&state));
            let v = PlayerView::from_simulator(&sim, id).unwrap();
            let city = v.player().capital;
            assert_eq!(
                v.iter_city_projects(city).any(|i| i == item),
                winner == Some(id)
            );
            assert_eq!(
                sim.execute(
                    id,
                    Command::City(CityOrder::Produce {
                        append: false,
                        city,
                        item
                    })
                )
                .is_ok(),
                winner == Some(id)
            );
        }
    }
}

#[test]
fn equal_projects_award_both_first_places_then_leave_the_current_list_during_lockout() {
    let mut sim = boundary(games_vote((true, 1), (true, 1)).snapshot(), 332);
    let item = athletes(&sim);
    for actor in [A, B] {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_active_player(actor);
        sim = restore(&state);
        let city = capital(sim.state(), actor);
        sim.execute(
            actor,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        assert_eq!(
            economy::credit_production(
                &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
                city,
                20000
            ),
            Some(item)
        );
        sim = resume(restore(&state));
    }
    let mut next = resume(boundary(sim.snapshot(), 361));
    for (id, bonus) in [(A, 2), (B, 1)] {
        let view = PlayerView::from_simulator(&next, id).unwrap();
        let game = view.competitions().next().unwrap();
        assert_eq!(
            (game.stage, game.score(A), game.score(B)),
            (Stage::Completed, Some(50), Some(50))
        );
        assert_eq!(
            standings(&game.entrants),
            [
                Standing {
                    actor: A,
                    first: true,
                    top: true,
                    bottom: false
                },
                Standing {
                    actor: B,
                    first: true,
                    top: false,
                    bottom: true
                }
            ]
        );
        assert_eq!(points(&next, id), points(&sim, id) + 1);
        let r = view.player().competition_rewards;
        assert_eq!((r.campus_tourism, r.stadium_tourism), (2, bonus));
    }
    vote_all(&mut next);
    let next = resume(boundary(next.snapshot(), 362));
    for actor in [A, B] {
        // The Atomic era countdown also finished on 361. The Climate
        // Accords are current alongside the Games result for one round.
        let v = PlayerView::from_simulator(&next, actor).unwrap();
        let current: Vec<_> = v.competitions().map(|c| (c.kind, c.stage)).collect();
        assert_eq!(current, [(Kind::ClimateAccords, Stage::Active)]);
    }
    assert!(
        next.state()
            .congress()
            .competition(Kind::WorldGames)
            .is_some()
    );
}

fn eliminate(w: &mut WorldMut<'_>, actor: PlayerId) {
    let settler = w
        .state()
        .units()
        .iter()
        .find_map(|(id, u)| {
            (u.owner == actor && u.kind == c6_core::UnitKind::Settler).then_some(id)
        })
        .unwrap();
    w.remove_unit(settler);
    assert_eq!(lifecycle::reconcile_defeats(w), [actor]);
}

#[test]
fn pending_injection_survives_loss_of_a_voter_but_new_contests_require_both_seats() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Information);
    w.set_turn(391);
    congress::advance(&mut w);
    let mut sim = restore(&s);
    vote_all(&mut sim);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let remaining = w
        .state()
        .congress()
        .competitions
        .iter()
        .find(|c| c.stage == Stage::Proposed)
        .unwrap()
        .kind;
    eliminate(&mut w, B);
    w.set_world_era(Era::Future);
    w.set_turn(421);
    congress::advance(&mut w);
    let mut sim = resume(restore(&s));
    assert_eq!(
        sim.state().congress().agenda.last(),
        Some(&Issue::Competition(remaining))
    );
    assert!(
        sim.state()
            .congress()
            .competition(Kind::SpaceStation)
            .is_none()
    );
    for issue in sim.state().congress().agenda.clone() {
        vote(&mut sim, A, issue, true, 1);
    }
    let c = sim.state().congress().competition(remaining).unwrap();
    assert_eq!(
        (c.stage, c.start, c.score(A), c.score(B)),
        (Stage::Approved, 421, Some(0), None)
    );
}

#[test]
fn losing_the_only_supporter_before_activation_averts_the_event_without_a_result() {
    for (stage, expected) in [
        (Stage::Approved, Stage::Rejected),
        (Stage::Active, Stage::Completed),
    ] {
        let mut state = duel();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_world_era(Era::Modern);
        let kind = Kind::WorldsFair;
        let turn = if stage == Stage::Approved { 301 } else { 302 };
        w.set_turn(turn);
        {
            let c = w.congress_mut();
            c.next_session = 331;
            c.competitions.push(Competition {
                kind,
                stage,
                start: 301,
                end: 331,
                entrants: vec![Entrant {
                    player: B,
                    score: 23,
                }],
            });
        };
        eliminate(&mut w, B);
        let sim = resume(boundary(state, turn + 1));
        let c = sim.state().congress().competition(kind).unwrap();
        assert_eq!((c.stage, c.end), (expected, turn));
        assert!(c.entrants.is_empty());
        assert_eq!(points(&sim, A), 0);
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .competitions()
                .count(),
            usize::from(stage == Stage::Active)
        );
    }
}

#[test]
fn public_works_adds_to_the_project_multiplier_in_both_estimates_and_investment() {
    let r = stock_rules();
    let mut s = opening();
    let city = capital(&s, A);
    let plot = nearby(&s, city, 1, 1);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Information);
    w.set_turn(391);
    {
        let c = w.congress_mut();
        c.next_session = 421;
        c.agenda = vec![Issue::PublicWorks];
    };
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Rocketry.index());
    let gov = r
        .governments
        .iter()
        .find(|g| g.key == "synthetic_technocracy")
        .unwrap()
        .kind;
    w.player_mut(A).unwrap().set_government(gov);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Spaceport,
            plot,
        },
    );
    refresh(&mut w);
    for (support, scale) in [(true, 256 + 76 + 256), (false, 256 + 76 - 128)] {
        let mut sim = restore(&s);
        for actor in [A, B] {
            sim.execute(
                actor,
                ballot(Target::Project(ProjectKind::EarthSatellite), support),
            )
            .unwrap();
        }
        let item = ProductionItem::Project(ProjectKind::EarthSatellite);
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut context);
        w.edit_city(city, |c| {
            c.production_overflow = 0;
            c.overflow_fraction = 0;
        });
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            economy::production_turns(r, w.state(), c, item, 1000),
            Some((900 * 256 + 10 * scale - 1) / (10 * scale))
        );
        economy::credit_production(&mut w, city, 25600);
        assert_eq!(
            w.state().cities().get(city).unwrap().queue[0].progress,
            100 * scale
        );
    }
}
