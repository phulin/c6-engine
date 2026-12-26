use super::*;

fn clear(sim: &mut Simulator, unit: UnitId) -> Simulator {
    sim.execute(A, Command::MoveUnit { unit, to: plot(10) })
        .unwrap();
    let mut state = sim.snapshot();
    let t = &state.tribes()[0];
    assert!(!t.alive);
    assert_eq!(t.rampage_target, Some(A));
    state.world_mut(&mut DeltaLog::new()).set_active_player(C);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

#[test]
fn a_scout_attacks_the_disperser_even_at_lethal_odds() {
    let ids = stock_rules().1;
    let (mut sim, (unit, scout)) = scenario(PLAYERS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let (_, scout) = camp(w, 10, 11);
        w.edit_unit(scout, |u| u.hp = 1);
        let other = spawn(w, B, ids.scout, 12);
        w.edit_unit(other, |u| u.hp = 1);
        (spawn(w, A, ids.warrior, 9), scout)
    });
    let mut sim = clear(&mut sim, unit);
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Attack {
            attacker: scout,
            mode: AttackMode::Melee,
            plot: plot(10)
        }
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().units().get(scout).is_none());
}

#[test]
fn a_former_guard_advances_and_resumes_fire_across_a_save() {
    let ids = stock_rules().1;
    let (mut sim, (unit, archer)) = scenario(PLAYERS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let (t, scout) = camp(w, 10, 11);
        w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
        let archer = spawn(w, C, ids.archer, 13);
        w.edit_unit(archer, |u| u.tribe = Some(t));
        w.edit_tribe(t, |t| t.defender = archer);
        spawn(w, B, ids.warrior, 15);
        (spawn(w, A, ids.warrior, 9), archer)
    });
    let mut sim = clear(&mut sim, unit);
    assert!(sim.state().tribes()[0].defender.is_none());
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::MoveUnit {
            unit: archer,
            to: plot(12)
        }
    );
    sim.execute(C, cmd).unwrap();
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    let shot = choose(&sim, &mut restored);
    assert_eq!(shot, choose(&sim, &mut ai));
    assert_eq!(
        shot,
        Command::Attack {
            attacker: archer,
            mode: AttackMode::Ranged,
            plot: plot(10)
        }
    );
    sim.execute(C, shot).unwrap();
}

#[test]
fn an_undefended_civilian_is_captured_by_movement() {
    let ids = stock_rules().1;
    let (mut sim, (unit, scout)) = scenario(PLAYERS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let (_, scout) = camp(w, 10, 11);
        (spawn(w, A, ids.builder, 9), scout)
    });
    let mut sim = clear(&mut sim, unit);
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::MoveUnit {
            unit: scout,
            to: plot(10)
        }
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().units().get(unit).unwrap().owner, C);
}

#[test]
fn only_the_primary_layer_identifies_the_target_and_a_refounded_site_updates_survivors() {
    let (rules, ids) = stock_rules();
    scenario(PLAYERS, |w| {
        let (t, _) = camp(w, 10, 11);
        for kind in [ids.trader, ids.spy, ids.missionary] {
            spawn(w, A, kind, 10);
        }
        assert!(w.remove_camp(rules, plot(10)));
        assert_eq!(w.state().tribes()[t.index()].rampage_target, None);
        let (next, _) = camp(w, 10, 12);
        spawn(w, B, ids.warrior, 10);
        assert!(w.remove_camp(rules, plot(10)));
        for id in [t, next] {
            assert_eq!(w.state().tribes()[id.index()].rampage_target, Some(B));
        }
    });
}

#[test]
fn equal_distance_uses_plot_order_even_when_a_later_target_is_an_easier_kill() {
    let ids = stock_rules().1;
    let (mut sim, (unit, scout)) = scenario(PLAYERS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let (_, scout) = camp(w, 10, 11);
        let other = spawn(w, A, ids.scout, 12);
        w.edit_unit(other, |u| u.hp = 1);
        (spawn(w, A, ids.warrior, 9), scout)
    });
    let mut sim = clear(&mut sim, unit);
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Attack {
            attacker: scout,
            mode: AttackMode::Melee,
            plot: plot(10)
        }
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn a_melee_follow_up_requires_movement_after_entering_the_target_zone() {
    let ids = stock_rules().1;
    for (kind, stops) in [(ids.archer, false), (ids.warrior, true)] {
        let (mut sim, (unit, scout)) = scenario(PLAYERS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            let (_, scout) = camp(w, 10, 12);
            (spawn(w, A, kind, 9), scout)
        });
        let mut sim = clear(&mut sim, unit);
        let mut ai = NpcDriver::new();
        let movement = choose(&sim, &mut ai);
        assert_eq!(
            movement,
            Command::MoveUnit {
                unit: scout,
                to: plot(11)
            }
        );
        sim.execute(C, movement).unwrap();
        let cmd = choose(&sim, &mut ai);
        if stops {
            assert_eq!(
                sim.state().units().get(scout).unwrap().movement,
                MovementPoints::ZERO
            );
            assert_eq!(cmd, Command::EndTurn);
            continue;
        }
        assert_eq!(
            cmd,
            Command::Attack {
                attacker: scout,
                mode: AttackMode::Melee,
                plot: plot(10)
            }
        );
        sim.execute(C, cmd).unwrap();
    }
}
