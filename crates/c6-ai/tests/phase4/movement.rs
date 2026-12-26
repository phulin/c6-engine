use super::*;
use c6_sim::movement::{prepare_step, reachable_plots};

#[test]
fn embarkation_charges_excess_on_exit_including_after_restore() {
    let (r, ids) = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(r.embark_tech.unwrap().index());
        for x in 4..=8 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let id = spawn(w, A, ids.horseman, 3);
        w.edit_unit(id, |u| {
            u.movement = MovementPoints::from_q8(4 * 256 + 1);
            u.movement_start = u.movement;
        });
        id
    });
    let mut rt = SimRuntime::rebuild(sim.state());
    let reach = reachable_plots(r, sim.state(), &mut rt, unit);
    assert!(reach.contains(&(plot(5), MovementPoints::ZERO)));
    sim.execute(A, Command::MoveUnit { unit, to: plot(4) })
        .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.movement.q8(), 769);
    assert_eq!(u.exit_cost.q8(), 513);
    let state = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert_eq!(
        prepare_step(r, sim.state(), sim.runtime(), A, unit, plot(5))
            .unwrap()
            .cost
            .q8(),
        769
    );
    sim.execute(A, Command::MoveUnit { unit, to: plot(5) })
        .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert!(u.movement.is_zero() && u.exit_cost.is_zero());
    assert_eq!(
        serde_json::from_str::<MovementPoints>("4").unwrap(),
        MovementPoints::ONE
    );
}

#[test]
fn escorts_validate_both_stacks_move_together_and_unlink_on_loss() {
    let ids = stock_rules().1;
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        let guard = spawn(w, A, ids.horseman, 5);
        let charge = spawn(w, A, ids.builder, 5);
        spawn(w, A, ids.settler, 6);
        (guard, charge)
    });
    sim.execute(A, Command::Escort { guard, charge }).unwrap();
    let before = sim.snapshot();
    assert!(
        sim.execute(
            A,
            Command::MoveUnit {
                unit: guard,
                to: plot(6)
            }
        )
        .is_err()
    );
    assert_eq!(sim.state(), &before);
    sim.execute(
        A,
        Command::MoveUnit {
            unit: charge,
            to: plot(4),
        },
    )
    .unwrap();
    for id in [guard, charge] {
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(u.plot, plot(4));
        assert_eq!(u.movement, MovementPoints::ONE);
    }
    let mut restored = sim.snapshot();
    restored.world_mut(&mut DeltaLog::new()).remove_unit(guard);
    assert!(restored.units().get(charge).unwrap().escort.is_none());
    sim.execute(A, Command::BreakEscort { unit: guard })
        .unwrap();
    assert!(sim.state().units().get(charge).unwrap().escort.is_none());
}
