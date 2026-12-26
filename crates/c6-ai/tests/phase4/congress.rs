use super::*;
use c6_rules::{Era, GreatPersonClass, UnitClass};
use c6_sim::diplomacy::congress::advance;
use c6_state::congress::{Issue, Resolution, Target::*, Vote};

fn session(era: Era) -> (Simulator, UnitId) {
    scenario(&[PlayerKind::Major; 3], |w| {
        for (player, x) in [(A, 2), (B, 9), (C, 16)] {
            found(w, player, x);
            w.player_mut(player).unwrap().diplomatic_favor = 100;
        }
        let unit = spawn(w, A, stock_rules().1.warrior, 4);
        w.set_world_era(era);
        advance(w, &mut vec![]);
        unit
    })
}

#[test]
fn sealed_ballots_resolve_side_before_target_and_expire() {
    let (mut sim, unit) = session(Era::Medieval);
    let mut log = DeltaLog::new();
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
        let mut state: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        state.world_mut(&mut log).set_active_player(actor);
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
    assert_eq!(strength(&sim), base);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    w.set_turn(2);
    advance(&mut w, &mut vec![]);
    let sim = Simulator::from_snapshot(state);
    assert_eq!(strength(&sim), base + 5);
    for (id, favor, points) in [(A, 70, 2), (B, 95, 1), (C, 100, 1)] {
        let p = sim.state().players().get(id).unwrap();
        assert_eq!(
            (p.diplomatic_favor, p.diplomatic_victory_points),
            (favor, points)
        );
    }
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    w.set_turn(31);
    advance(&mut w, &mut vec![]);
    assert_eq!(strength(&Simulator::from_snapshot(state)), base);
}

#[test]
fn modern_votes_award_diplomatic_points_and_trigger_victory() {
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
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.player_mut(A).unwrap().diplomatic_victory_points = 17;
    w.set_turn(2);
    advance(&mut w, &mut vec![]);
    let victory = lifecycle::evaluate_victory(&state).unwrap();
    assert_eq!(victory.kind, c6_state::VictoryKind::Diplomacy);
    assert_eq!(victory.winner, A);
}
