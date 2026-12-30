use super::*;
use c6_sim::{CombatOrder, MovementOrder};

fn clear(sim: &mut Simulator, unit: UnitId) -> Simulator {
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let t = &state.tribes()[0];
    assert!(!t.alive);
    assert_eq!(t.rampage_target, Some(A));
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(C);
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
        Command::Combat(CombatOrder::Attack {
            attacker: scout,
            mode: AttackMode::Melee,
            plot: plot(10)
        })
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
        Command::Movement(MovementOrder::MoveUnit {
            unit: archer,
            to: plot(12)
        })
    );
    sim.execute(C, cmd).unwrap();
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    let shot = choose(&sim, &mut restored);
    assert_eq!(shot, choose(&sim, &mut ai));
    assert_eq!(
        shot,
        Command::Combat(CombatOrder::Attack {
            attacker: archer,
            mode: AttackMode::Ranged,
            plot: plot(10)
        })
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
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(10)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().units().get(unit).is_none());
    let replacement = *sim.state().players().get(C).unwrap().units.last().unwrap();
    assert_eq!(sim.state().captured_from(replacement), Some(A));
    let captive = sim.state().units().get(replacement).unwrap();
    assert_eq!(captive.kind, ids.builder);
    assert_eq!(captive.tribe, sim.state().units().get(scout).unwrap().tribe);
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
        Command::Combat(CombatOrder::Attack {
            attacker: scout,
            mode: AttackMode::Melee,
            plot: plot(10)
        })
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
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(11)
            })
        );
        sim.execute(C, movement).unwrap();
        let cmd = choose(&sim, &mut ai);
        let moved = sim.state().units().get(scout).unwrap();
        assert_eq!(moved.moved_into_zoc, stops);
        assert_eq!(moved.movement, MovementPoints::from_whole(2));
        assert_eq!(
            cmd,
            Command::Combat(CombatOrder::Attack {
                attacker: scout,
                mode: AttackMode::Melee,
                plot: plot(10)
            })
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn survivors_move_to_exposed_targets_then_plunder_or_condemn_after_restore() {
    let ids = stock_rules().1;
    for kind in [ids.trader, ids.missionary] {
        let (mut sim, (unit, scout, target)) = scenario(PLAYERS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let (_, scout) = camp(w, 10, 13);
            let target = spawn(w, A, kind, 12);
            if kind == ids.trader {
                w.add_trade_route(c6_sim::state::TradeRoute {
                    owner: A,
                    origin: home,
                    destination: away,
                    trader_unit: target,
                    path: Vec::new(),
                    started_turn: 1,
                    turns_remaining: 5,
                });
            } else {
                let faith = crate::layers::religion(w, A, home);
                w.edit_unit(target, |u| u.religion = Some(faith));
            }
            (spawn(w, A, ids.warrior, 9), scout, target)
        });
        let mut sim = clear(&mut sim, unit);
        let mut ai = NpcDriver::new();
        let first = choose(&sim, &mut ai);
        assert_eq!(
            first,
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(12)
            })
        );
        sim.execute(C, first).unwrap();
        assert_eq!(sim.state().units().get(target).unwrap().owner, A);
        let mut restored = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        let second = choose(&sim, &mut restored);
        assert_eq!(
            second,
            if kind == ids.trader {
                Command::Combat(CombatOrder::PlunderTradeRoute { unit: scout })
            } else {
                Command::Combat(CombatOrder::CondemnHeretic { unit: scout })
            }
        );
        sim.execute(C, second).unwrap();
        assert!(sim.state().units().get(target).is_none());
        assert!(sim.state().trade_routes().is_empty());
    }
}

#[test]
fn a_survivor_does_not_retarget_a_replacement_between_rampage_orders() {
    let ids = stock_rules().1;
    let (mut sim, (victim, scout, archer)) = scenario(PLAYERS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let (tribe, scout) = camp(w, 10, 11);
        let archer = spawn(w, C, ids.archer, 12);
        w.edit_unit(archer, |u| u.tribe = Some(tribe));
        (spawn(w, A, ids.warrior, 9), scout, archer)
    });
    let mut sim = clear(&mut sim, victim);
    let mut ai = NpcDriver::new();
    let first = choose(&sim, &mut ai);
    assert_eq!(
        first,
        Command::Combat(CombatOrder::Attack {
            attacker: scout,
            mode: AttackMode::Melee,
            plot: plot(10)
        })
    );
    sim.execute(C, first).unwrap();
    let shot = Command::Combat(CombatOrder::Attack {
        attacker: archer,
        mode: AttackMode::Ranged,
        plot: plot(10),
    });
    let mut saved = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = saved.world_mut(&mut context);
    w.remove_unit(victim);
    spawn(&mut w, A, ids.warrior, 10);
    let replacement = Simulator::from_snapshot(saved);
    replacement.validate(C, &shot).unwrap();
    let mut cold = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    assert_ne!(cold.decide(&replacement).command(), &shot);
    assert_eq!(choose(&sim, &mut ai), shot);
    sim.execute(C, shot).unwrap();
}
