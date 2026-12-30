use crate::*;
use PlayerKind::*;
use c6_ai::{NpcDriver, npc::ActivationPhase};
use c6_core::UnitKind;

#[test]
fn phase_cursor_and_rng_survive_every_city_state_order() {
    let (mut sim, _) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        found(w, C, 10);
        spawn(w, C, UnitKind::Archer, 10);
        spawn(w, C, UnitKind::Warrior, 11);
    });
    let mut driver = NpcDriver::new();
    let mut seen = Vec::new();
    for _ in 0..40 {
        let mut restored = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
        );
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        let decision = driver.decide_from_view(&view, None);
        let cmd = decision.command().clone();
        assert_eq!(restored.decide_from_view(&view, None), decision);
        assert_eq!(driver.state(), restored.state());
        let phase = driver.state().seats[C.index()].activation.phase();
        assert!(
            seen.last().is_none_or(|&last| last <= phase),
            "{seen:?} -> {phase:?}"
        );
        seen.push(phase);
        if cmd == Command::EndTurn {
            for stage in [
                ActivationPhase::Research,
                ActivationPhase::Economy,
                ActivationPhase::Movement,
                ActivationPhase::End,
            ] {
                assert!(seen.contains(&stage), "missing {stage:?} in {seen:?}")
            }
            return;
        }
        sim.execute_decision(C, decision).unwrap();
    }
    panic!("activation failed to finish: {seen:?}")
}

#[test]
fn capture_decision_preempts_wander_completion_without_restarting_research() {
    let (mut sim, city) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        let city = found(w, C, 11);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Archer, 11);
        city
    });
    let mut driver = NpcDriver::new();
    for _ in 0..20 {
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        let decision = driver.decide_from_view(&view, None);
        let cmd = decision.command().clone();
        let finished = matches!(cmd, Command::Movement(MovementOrder::FinishMoves { .. }));
        assert_ne!(cmd, Command::EndTurn);
        sim.execute_decision(C, decision).unwrap();
        if finished {
            break;
        }
    }
    assert_eq!(
        driver.state().seats[C.index()].activation.phase(),
        ActivationPhase::Movement
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state
        .world_mut(&mut context)
        .set_pending_capture(Some(c6_sim::state::PendingCapture {
            city,
            previous_owner: A,
        }));
    let mut sim = Simulator::from_snapshot(state);
    let mut driver = NpcDriver::from_state(driver.state().clone());
    let before = sim.state().rng().gameplay;
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let decision = driver.decide_from_view(&view, None);
    let cmd = decision.command().clone();
    assert_eq!(
        cmd,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep
        })
    );
    assert!(!decision.has_draws());
    assert_eq!(
        driver.state().seats[C.index()].activation.phase(),
        ActivationPhase::Movement
    );
    sim.execute_decision(C, decision).unwrap();
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(
        driver.decide_from_view(&view, None),
        Command::EndTurn.into()
    );
    assert_eq!(sim.state().rng().gameplay, before);
}

#[test]
fn interleaved_seats_cannot_borrow_each_others_targets_or_phase() {
    let d = PlayerId::new(3);
    let (sim, (attacker, guard)) = scenario(&[Major, Major, CityState, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 8);
        found(w, d, 16);
        w.set_war(C, A, true);
        let enemy = spawn(w, A, UnitKind::Warrior, 6);
        w.edit_unit(enemy, |u| u.hp = 1);
        w.set_active_player(C);
        // A garrison joins a volley only if a field unit also has a shot.
        // The healthy guard fires first and finishes the wounded target.
        let attacker = spawn(w, C, UnitKind::Archer, 8);
        let support = spawn(w, C, UnitKind::Archer, 7);
        w.edit_unit(support, |u| u.hp = 95);
        (attacker, spawn(w, d, UnitKind::Archer, 16))
    });
    let mut other = sim.snapshot();
    other
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(d);
    let mut games = [sim, Simulator::from_snapshot(other)];
    let mut driver = NpcDriver::new();
    let mut acted = [false; 2];
    let mut finished = [false; 2];
    for _ in 0..24 {
        for (i, seat) in [C, d].into_iter().enumerate() {
            if finished[i] {
                continue;
            }
            let v = PlayerView::from_simulator(&games[i], seat).unwrap();
            let mut cold = driver.clone();
            let decision = driver.decide_from_view(&v, None);
            let cmd = decision.command().clone();
            assert_eq!(cold.decide_from_view(&v, None), decision);
            assert_eq!(cold.state(), driver.state());
            if cmd == Command::EndTurn {
                finished[i] = true;
                continue;
            }
            match cmd {
                Command::Combat(CombatOrder::Attack {
                    attacker: unit,
                    plot: target,
                    ..
                }) => {
                    assert_eq!((seat, unit, target), (C, attacker, plot(6)));
                    acted[0] = true;
                }
                Command::Movement(
                    MovementOrder::MoveUnit { unit, .. } | MovementOrder::MoveVia { unit, .. },
                ) if unit == guard => {
                    assert_eq!(seat, d);
                    acted[1] = true;
                }
                _ => {}
            }
            games[i].execute_decision(seat, decision).unwrap();
        }
        if finished == [true; 2] {
            break;
        }
    }
    assert_eq!(acted, [true; 2]);
    assert_eq!(finished, [true; 2]);
}
