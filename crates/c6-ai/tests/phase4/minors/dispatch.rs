use crate::*;
use PlayerKind::*;
use c6_ai::{NpcDriver, npc::ActivationPhase};
use c6_core::Rng;

#[test]
fn phase_cursor_and_rng_survive_every_city_state_order() {
    let ids = stock_rules().1;
    let (mut sim, _) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        spawn(w, C, ids.settler, 10);
        spawn(w, C, ids.archer, 10);
        spawn(w, C, ids.warrior, 11);
    });
    let mut driver = NpcDriver::new();
    let mut rng = Rng::from_seed(61);
    let mut seen = Vec::new();
    for _ in 0..40 {
        let mut restored = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
        );
        let mut branch_rng = rng;
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        let cmd = driver.choose_command(&view, &mut rng);
        assert_eq!(restored.choose_command(&view, &mut branch_rng), cmd);
        assert_eq!(rng, branch_rng);
        assert_eq!(driver.state(), restored.state());
        let phase = driver.state().seats[C.index()].activation.phase;
        assert!(
            seen.last().is_none_or(|&last| last <= phase),
            "{seen:?} -> {phase:?}"
        );
        seen.push(phase);
        if cmd == Command::EndTurn {
            for stage in [
                ActivationPhase::Setup,
                ActivationPhase::Research,
                ActivationPhase::Economy,
                ActivationPhase::Movement,
                ActivationPhase::Fortify,
                ActivationPhase::End,
            ] {
                assert!(seen.contains(&stage), "missing {stage:?} in {seen:?}")
            }
            return;
        }
        sim.execute(C, cmd).unwrap();
    }
    panic!("activation failed to finish: {seen:?}")
}

#[test]
fn capture_decision_preempts_fortification_without_restarting_research() {
    let (mut sim, city) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        let city = found(w, C, 11);
        w.set_active_player(C);
        spawn(w, C, stock_rules().1.archer, 11);
        city
    });
    let mut driver = NpcDriver::new();
    let mut rng = Rng::from_seed(29);
    for _ in 0..20 {
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        let cmd = driver.choose_command(&view, &mut rng);
        let fortifying = matches!(cmd, Command::Movement(MovementOrder::FortifyUnit { .. }));
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
        if fortifying {
            break;
        }
    }
    assert_eq!(
        driver.state().seats[C.index()].activation.phase,
        ActivationPhase::Fortify
    );
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    state
        .world_mut(&mut log)
        .set_pending_capture(Some(c6_state::PendingCapture {
            city,
            previous_owner: A,
        }));
    let mut sim = Simulator::from_snapshot(state);
    let mut driver = NpcDriver::from_state(driver.state().clone());
    let before = rng;
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let cmd = driver.choose_command(&view, &mut rng);
    assert_eq!(
        cmd,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep
        })
    );
    assert_eq!(rng, before);
    assert_eq!(
        driver.state().seats[C.index()].activation.phase,
        ActivationPhase::Fortify
    );
    sim.execute(C, cmd).unwrap();
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(driver.choose_command(&view, &mut rng), Command::EndTurn);
    assert_eq!(rng, before);
}

#[test]
fn interleaved_seats_cannot_borrow_each_others_targets_or_phase() {
    let ids = stock_rules().1;
    let d = PlayerId::new(3);
    let (sim, (attacker, guard)) = scenario(&[Major, Major, CityState, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 8);
        found(w, d, 16);
        w.set_war(C, A, true);
        let enemy = spawn(w, A, ids.warrior, 6);
        w.edit_unit(enemy, |u| u.hp = 1);
        w.set_active_player(C);
        // A garrison joins a volley only if a field unit also has a shot.
        // The healthy guard fires first and finishes the wounded target.
        let attacker = spawn(w, C, ids.archer, 8);
        let support = spawn(w, C, ids.archer, 7);
        w.edit_unit(support, |u| u.hp = 95);
        (attacker, spawn(w, d, ids.archer, 16))
    });
    let mut other = sim.snapshot();
    other.world_mut(&mut DeltaLog::new()).set_active_player(d);
    let mut games = [sim, Simulator::from_snapshot(other)];
    let mut driver = NpcDriver::new();
    let mut rng = Rng::from_seed(73);
    let mut acted = [false; 2];
    let mut finished = [false; 2];
    for _ in 0..24 {
        for (i, seat) in [C, d].into_iter().enumerate() {
            if finished[i] {
                continue;
            }
            let v = PlayerView::from_simulator(&games[i], seat).unwrap();
            let mut cold = driver.clone();
            let mut branch_rng = rng;
            let cmd = driver.choose_command(&v, &mut rng);
            assert_eq!(cold.choose_command(&v, &mut branch_rng), cmd);
            assert_eq!(cold.state(), driver.state());
            assert_eq!(branch_rng, rng);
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
                Command::Movement(MovementOrder::FortifyUnit { unit }) if unit == guard => {
                    assert_eq!(seat, d);
                    acted[1] = true;
                }
                _ => {}
            }
            games[i].execute(seat, cmd).unwrap();
        }
        if finished == [true; 2] {
            break;
        }
    }
    assert_eq!(acted, [true; 2]);
    assert_eq!(finished, [true; 2]);
}
