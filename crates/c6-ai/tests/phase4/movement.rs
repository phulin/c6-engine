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
