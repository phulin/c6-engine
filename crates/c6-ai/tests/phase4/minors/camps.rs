use super::*;
use c6_rules::barbarians::{TribeKind, TribeName};

fn guard(w: &mut WorldMut<'_>, camp: u32, x: u32, kind: UnitKind) -> UnitId {
    w.place_camp(plot(camp), 1);
    let tribe = w
        .start_tribe(
            plot(camp),
            TribeName {
                kind: TribeKind::Melee,
                number: camp as u8,
            },
        )
        .unwrap();
    let unit = spawn(w, C, kind, x);
    w.edit_unit(unit, |u| u.tribe = Some(tribe));
    w.edit_tribe(tribe, |t| t.defender = unit);
    unit
}

fn replay(sim: &Simulator, ai: &mut NpcDriver) -> Command {
    let mut copy = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let cmd = npc_order(sim, ai);
    assert_eq!(
        npc_order(&Simulator::from_snapshot(sim.snapshot()), &mut copy),
        cmd
    );
    assert_eq!(copy.state(), ai.state());
    cmd
}

#[test]
fn camp_order_survives_a_checkpoint_and_precedes_civilian_capture() {
    let i = stock_rules().1;
    let (mut sim, (first, second, field)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let second = guard(w, 14, 14, i.warrior);
        let first = guard(w, 7, 7, i.warrior);
        spawn(w, A, i.builder, 10);
        w.set_active_player(C);
        (first, second, spawn(w, C, i.warrior, 11))
    });
    let mut ai = NpcDriver::new();
    for expected in [
        MovementOrder::FortifyUnit { unit: first },
        MovementOrder::FinishMoves { unit: first },
        MovementOrder::FortifyUnit { unit: second },
        MovementOrder::FinishMoves { unit: second },
        MovementOrder::MoveUnit {
            unit: field,
            to: plot(10),
        },
    ] {
        let cmd = replay(&sim, &mut ai);
        assert_eq!(cmd, Command::Movement(expected));
        sim.execute(C, cmd).unwrap();
    }
    for id in [first, second] {
        let guard = sim.state().units().get(id).unwrap();
        assert_eq!(guard.fortified_turns, 1);
        assert!(guard.movement.is_zero());
    }
}

#[test]
fn first_reachable_designated_defender_returns_even_if_another_is_closer() {
    let i = stock_rules().1;
    let (mut sim, (first, near)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let first = guard(w, 13, 10, i.warrior);
        let near = guard(w, 8, 7, i.warrior);
        w.set_active_player(C);
        (first, near)
    });
    let mut ai = NpcDriver::new();
    let cmd = replay(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveVia {
            unit: first,
            via: vec![plot(9)],
            destination: plot(8)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().units().get(near).unwrap().plot, plot(7));
}

#[test]
fn ranged_guard_stays_against_multiple_threats_but_can_move_to_finish_the_last() {
    let i = stock_rules().1;
    for extra in [true, false] {
        let (mut sim, (guard, victim)) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            let g = guard(w, 10, 10, i.archer);
            let enemy = spawn(w, A, i.warrior, 7);
            w.edit_unit(enemy, |u| u.hp = 1);
            spawn(w, C, i.builder, 8);
            if extra {
                spawn(w, A, i.warrior, 13);
                spawn(w, C, i.builder, 12);
            }
            w.set_active_player(C);
            (g, enemy)
        });
        let mut ai = NpcDriver::new();
        let cmd = replay(&sim, &mut ai);
        if extra {
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::FortifyUnit { unit: guard })
            );
            sim.execute(C, cmd).unwrap();
            continue;
        }
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit {
                unit: guard,
                to: plot(9)
            })
        );
        sim.execute(C, cmd).unwrap();
        let mut moved = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = moved.world_mut(&mut context);
        w.move_unit(victim, plot(19));
        spawn(&mut w, A, i.warrior, 7);
        let mut stale = NpcDriver::from_state(ai.state().clone());
        let fire = Command::Combat(CombatOrder::Attack {
            attacker: guard,
            mode: AttackMode::Ranged,
            plot: plot(7),
        });
        assert_ne!(replay(&Simulator::from_snapshot(moved), &mut stale), fire);
        let cmd = replay(&sim, &mut ai);
        assert_eq!(cmd, fire);
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(victim).is_none());
    }
}

#[test]
fn camp_damage_order_uses_sight_then_plot_index_and_rejects_lethal_return_fire() {
    let i = stock_rules().1;
    for hp in [100, 12] {
        let (mut sim, (g, first)) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            let g = guard(w, 10, 10, i.archer);
            w.edit_unit(g, |u| u.hp = hp);
            spawn(w, A, i.warrior, 12);
            let first = spawn(w, A, i.warrior, 8);
            w.set_active_player(C);
            (g, first)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let direct = v
            .projected_attack(g, AttackMode::Ranged, plot(8))
            .unwrap()
            .forecast;
        let counter = v.forecast_return(g, first).unwrap();
        assert_eq!(direct.attacker_damage, 0);
        assert_eq!(counter.defender_damage >= i32::from(hp), hp == 12);
        let cmd = replay(&sim, &mut NpcDriver::new());
        let expected = if hp == 12 {
            Command::Movement(MovementOrder::FortifyUnit { unit: g })
        } else {
            Command::Combat(CombatOrder::Attack {
                attacker: g,
                mode: AttackMode::Ranged,
                plot: plot(8),
            })
        };
        assert_eq!(cmd, expected);
        sim.execute(C, cmd).unwrap();
    }
}
