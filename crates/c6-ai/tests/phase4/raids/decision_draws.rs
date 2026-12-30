use super::*;
use c6_core::UnitKind;
use c6_sim::Decision;

#[test]
fn two_patrols_consume_in_slot_order_before_their_moves_and_only_once() {
    let (mut sim, roster) = scenario(PLAYERS, |w| {
        found(w, A, 1);
        found(w, B, 22);
        w.set_active_player(C);
        let (tribe, scout) = camp(w, 11, 15);
        w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
        let guard = spawn(w, C, UnitKind::Warrior, 11);
        w.edit_unit(guard, |u| {
            u.tribe = Some(tribe);
            u.movement = MovementPoints::ZERO
        });
        let roster = [8, 14].map(|x| {
            // The tactical planner budgets a fresh turn even after movement.
            // Limit the terrain itself to a single accessible ring.
            let g = w.state().board().geometry();
            let outer = g
                .neighborhood(plot(x), 2)
                .filter(|&p| g.distance(plot(x), p) == 2)
                .collect::<Vec<_>>();
            for p in outer {
                w.set_terrain(p, Terrain::Mountain, false);
            }
            let id = spawn(w, C, UnitKind::Warrior, x);
            w.edit_unit(id, |u| {
                u.tribe = Some(tribe);
                u.movement = MovementPoints::ONE
            });
            id
        });

        roster
    });
    // Isolate the patrol from initial offers and future research draws.
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = c6_core::StockRng::from_seed(1);
    sim = Simulator::from_snapshot(state);
    let mut driver = NpcDriver::new();
    let mut issued = 0;
    for _ in 0..16 {
        let before = sim.snapshot();
        let mut cold = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
        );
        let mut log = vec![];
        let d = driver.decide_with_log(&sim, Some(&mut log));
        let mut copy = Simulator::from_snapshot(before.clone());
        assert_eq!(cold.decide(&copy), d);
        assert_eq!(before, *sim.state());
        if d.command() == &Command::EndTurn {
            break;
        }
        if d.has_draws() {
            // Seed 1 gives high words 16838, 38526. The second patrol has
            // one friendly formation blocking its otherwise open ring.
            assert_eq!(log, &[[(6, 1), (5, 2)][issued]]);
            assert!(
                matches!(*d.command(),Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==roster[issued])
            );
            issued += 1;
        }
        let saved = Decision::preview(copy.state(), C, None, |rng| {
            for &(bound, roll) in &log {
                assert_eq!(rng.below(bound.into()), u32::from(roll));
            }
            d.command().clone()
        });
        assert_eq!(d, saved);
        sim.validate_decision(C, &d).unwrap();
        assert_eq!(before, *sim.state());
        sim.execute_decision(C, d).unwrap();
        copy.execute_decision(C, saved).unwrap();
        assert_eq!(copy.state(), sim.state());
        assert_eq!(sim.state().rng().gameplay.call_count(), issued as u32);
        assert_eq!(sim.state().rng().policy, before.rng().policy);
        assert_eq!(sim.state().rng().map, before.rng().map);
    }
    assert_eq!(issued, 2);
    assert_eq!(sim.state().rng().gameplay.seed(), 2524885223);
}

#[test]
fn bad_receipt_or_rejected_order_cannot_spend_a_draw() {
    let (mut sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        spawn(w, C, UnitKind::Warrior, 10)
    });
    let decision = |actor, order| {
        Decision::preview(sim.state(), actor, None, |d| {
            d.below(1);
            Command::Movement(order)
        })
    };
    let valid = MovementOrder::FinishMoves { unit };
    let wrong = decision(A, valid.clone());
    let good = decision(C, valid);
    let invalid = decision(C, MovementOrder::MoveUnit { unit, to: plot(21) });
    let before = sim.snapshot();
    for d in [invalid, wrong] {
        assert!(sim.validate_decision(C, &d).is_err());
        assert!(sim.execute_decision(C, d).is_err());
        assert_eq!(sim.state(), &before);
    }
    for turn in [false, true] {
        let mut state = before.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if turn {
            w.set_turn(before.turn() + 1)
        } else {
            w.gameplay_rng().below(1);
        }
        let mut stale = Simulator::from_snapshot(state.clone());
        assert!(stale.execute_decision(C, good.clone()).is_err());
        assert_eq!(stale.state(), &state);
    }
    sim.execute_decision(C, good).unwrap();
    assert_eq!(
        sim.state().rng().gameplay.call_count(),
        before.rng().gameplay.call_count() + 1
    );
}

#[test]
fn major_policy_cannot_preview_or_commit_gameplay_draws() {
    let (mut sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(A);
        spawn(w, A, UnitKind::Warrior, 10)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        view.preview_decision(None, |_| panic!("major cursor"))
            .is_none()
    );
    let decision = Decision::preview(sim.state(), A, None, |rng| {
        rng.below(2);
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) })
    });
    let before = sim.snapshot();
    sim.validate(A, decision.command()).unwrap();
    assert!(sim.execute_decision(A, decision).is_err());
    assert_eq!(sim.state(), &before);
}
