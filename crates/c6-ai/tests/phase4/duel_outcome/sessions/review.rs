//! Congress review and activation boundaries on the stock two-major map.
use super::*;
use c6_sim::state::congress::{Competition, Entrant, Tier};

#[test]
fn simultaneous_project_contests_pay_in_creation_order_before_the_final_vote() {
    let mut s = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Future);
    w.set_turn(500);
    w.edit_player(A, |player| player.diplomatic_victory_points = 18);
    {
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
        })
    };
    let r = stock_rules();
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
            economy::complete_item(&mut w, city, ProductionItem::Project(project.kind));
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
    sim.execute(last, Command::EndTurn).unwrap();

    assert!(sim.state().victory().is_none());
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let contests: Vec<_> = v.competitions().collect();
    assert_eq!(contests[0].tier(A), Some(Tier::First));
    assert_eq!(contests[0].tier(B), Some(Tier::First));
    assert_eq!(contests[1].tier(B), None);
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
    assert_eq!(
        restore(sim.state()).state().victory(),
        sim.state().victory()
    );
}
