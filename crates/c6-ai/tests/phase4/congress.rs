use super::*;
use c6_rules::{Era, GreatPersonClass, UnitClass};
use c6_sim::diplomacy::congress::advance;
use c6_sim::state::congress::{Issue, Resolution, Target::*, Vote};

fn session(era: Era) -> (Simulator, UnitId) {
    scenario(&[PlayerKind::Major; 3], |w| {
        for (player, x) in [(A, 2), (B, 9), (C, 16)] {
            found(w, player, x);
            w.player_mut(player).unwrap().set_diplomatic_favor(100);
        }
        let unit = spawn(w, A, stock_rules().1.warrior, 4);
        w.set_world_era(era);
        w.edit_congress(|c| {
            c.agenda = if era >= Era::Modern {
                vec![Issue::DiplomaticVictory]
            } else {
                vec![Issue::MilitaryAdvisory, Issue::Patronage]
            };
            c.next_session = 31;
        });
        w.set_met(A, B);
        w.set_met(A, C);
        unit
    })
}

#[test]
fn sealed_ballots_resolve_side_before_target_and_expire() {
    let (mut sim, unit) = session(Era::Medieval);
    let mut context = c6_sim::SimRuntime::setup();
    let strength = |s: &Simulator| {
        c6_sim::combat::evaluate_unit_strength(
            s.rules(),
            s.state(),
            s.runtime(),
            unit,
            true,
            AttackMode::Melee,
            None,
            plot(4),
            plot(5),
        )
    };
    let base = strength(&sim);
    assert_eq!(
        sim.iter_obligations(A).next(),
        Some(Obligation::Vote(Issue::MilitaryAdvisory))
    );
    let military = |class, support, votes| {
        Command::Vote(Vote {
            choice: Resolution {
                target: Units(class),
                support,
            },
            votes,
        })
    };
    let before = sim.snapshot();
    for bad in [
        military(UnitClass::Melee, true, 6),
        military(UnitClass::Melee, true, 0),
        military(UnitClass::Civilian, true, 1),
    ] {
        assert!(sim.execute(A, bad).is_err());
        assert_eq!(sim.state(), &before);
    }
    for (actor, class, side, count) in [
        (A, UnitClass::Melee, true, 3),
        (B, UnitClass::Ranged, true, 2),
        (C, UnitClass::Siege, false, 4),
    ] {
        let state: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        assert_eq!(state.active_player(), actor);
        assert_eq!(strength(&sim), base);
        sim = Simulator::from_snapshot(state);
        sim.execute(actor, military(class, side, count)).unwrap();
        assert!(sim.execute(actor, military(class, side, 1)).is_err());
        sim.execute(
            actor,
            Command::Vote(Vote {
                choice: Resolution {
                    target: GreatPeople(GreatPersonClass::Scientist),
                    support: false,
                },
                votes: 1,
            }),
        )
        .unwrap();
        assert!(
            !sim.iter_obligations(actor)
                .any(|o| matches!(o, Obligation::Vote(_)))
        );
    }
    assert_eq!(strength(&sim), base + 5);
    for (id, favor, points) in [(A, 70, 2), (B, 95, 1), (C, 100, 1)] {
        let p = sim.state().players().get(id).unwrap();
        assert_eq!(
            (p.diplomatic_favor, p.diplomatic_victory_points),
            (favor, points)
        );
    }
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_turn(31);
    advance(&mut w, &mut vec![]);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(strength(&sim), base + 5);
    finish(&mut sim);
    assert_eq!(strength(&sim), base);
}

#[test]
fn modern_votes_award_diplomatic_points_and_trigger_victory() {
    for enabled in [true, false] {
        let (mut sim, _) = session(Era::Modern);
        let vote = Command::Vote(Vote {
            choice: Resolution {
                target: Player(A),
                support: true,
            },
            votes: 1,
        });
        sim.execute(A, vote).unwrap();
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_victory_options(c6_sim::state::VictoryOptions {
            diplomacy: enabled,
            ..Default::default()
        });
        w.player_mut(A).unwrap().set_diplomatic_victory_points(17);
        let score = |s: &GameState, id| s.players().get(id).unwrap().ages.era_score;
        let baseline = [A, B, C].map(|id| score(w.state(), id));
        let mut sim = Simulator::from_snapshot(state);
        for voter in [B, C] {
            sim.execute(
                voter,
                Command::Vote(Vote {
                    choice: Resolution {
                        target: Player(A),
                        support: true,
                    },
                    votes: 1,
                }),
            )
            .unwrap();
        }
        // A successful matching ballot also grants VP but never the resolution moment.
        assert_eq!(
            [A, B, C].map(|id| score(sim.state(), id)),
            [baseline[0] + 2, baseline[1], baseline[2]]
        );
        assert!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .diplomatic_victory_points
                >= 20
        );
        if !enabled {
            assert!(sim.state().victory().is_none());
            continue;
        }
        let victory = sim.state().victory().unwrap();
        assert_eq!(victory.kind, c6_sim::state::VictoryKind::Diplomacy);
        assert_eq!(victory.winner, A);
    }
}

pub(super) fn finish(sim: &mut Simulator) -> Vec<GameEvent> {
    let mut events = vec![];
    while !sim.state().congress().agenda.is_empty() {
        let actor = sim.state().active_player();
        let view = PlayerView::from_simulator(sim, actor).unwrap();
        let Obligation::Vote(issue) = view.iter_obligations().next().unwrap() else {
            panic!()
        };
        let target = view.congress_targets(issue)[0];
        assert!(sim.validate(actor, &Command::EndTurn).is_err());
        events.extend(
            sim.execute(
                actor,
                Command::Vote(Vote {
                    choice: Resolution {
                        target,
                        support: true,
                    },
                    votes: 1,
                }),
            )
            .unwrap()
            .events,
        );
    }
    events
}
#[path = "congress/regular.rs"]
mod regular;

#[path = "congress/competitions.rs"]
mod competitions;

#[path = "congress/aid.rs"]
mod aid;
#[path = "congress/hostile.rs"]
mod hostile;
