use super::*;

fn resume(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

fn volley() -> (Simulator, (UnitId, UnitId, UnitId)) {
    let ids = stock_rules().1;
    scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(10), 1);
        spawn(w, C, ids.builder, 10);
        let target = spawn(w, A, ids.warrior, 8);
        w.edit_unit(target, |u| u.hp = 1);
        w.set_active_player(C);
        (
            spawn(w, C, ids.archer, 5),
            spawn(w, C, ids.archer, 11),
            target,
        )
    })
}

#[test]
fn both_archers_move_before_firing_and_the_kill_invalidates_the_second_shot() {
    let (mut sim, (first, second, target)) = volley();
    let mut ai = NpcDriver::new();
    for expected in [
        Command::Movement(MovementOrder::MoveUnit {
            unit: first,
            to: plot(6),
        }),
        Command::Movement(MovementOrder::MoveUnit {
            unit: second,
            to: plot(10),
        }),
        Command::Combat(CombatOrder::Attack {
            attacker: first,
            mode: AttackMode::Ranged,
            plot: plot(8),
        }),
    ] {
        let mut restored = resume(&ai);
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, expected);
        assert_eq!(cmd, npc_order(&sim, &mut restored));
        sim.execute(C, cmd).unwrap();
    }
    assert!(sim.state().units().get(target).is_none());
    let mut restored = resume(&ai);
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(cmd, npc_order(&sim, &mut restored));
    assert!(!matches!(cmd, Command::Combat(CombatOrder::Attack { .. })));
}

#[test]
fn blocked_destination_is_not_a_firing_origin_even_if_friendly_transit_is_legal() {
    let (mut sim, (first, second, _)) = volley();
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    sim.execute(C, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let block = spawn(&mut w, C, stock_rules().1.warrior, 10);
    w.edit_unit(block, |u| u.movement = MovementPoints::ZERO);
    let sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(
        !v.spatial_queries()
            .attack_origins(second, AttackMode::Ranged, plot(8), 1)
            .contains(&plot(10))
    );
    let cmd = npc_order(&sim, &mut resume(&ai));
    assert!(
        matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==first),
        "{cmd:?}"
    );
}

#[test]
fn unseen_target_is_not_a_projection_and_a_lost_spotter_cancels_queued_approach() {
    let (mut sim, (_, second, _)) = volley();
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    sim.execute(C, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    state
        .world_mut(&mut log)
        .update_player_sight(C, |p, _, _| p.visible.clear());
    let sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(
        v.projected_attack(second, AttackMode::Ranged, plot(8))
            .is_none()
    );
    assert!(
        v.spatial_queries()
            .attack_origins(second, AttackMode::Ranged, plot(8), 1)
            .is_empty()
    );
    let cmd = npc_order(&sim, &mut resume(&ai));
    assert!(!matches!(cmd, Command::Combat(CombatOrder::Attack { .. })));
}

#[test]
fn contested_firing_position_goes_to_the_greater_expected_damage() {
    let ids = stock_rules().1;
    let (mut sim, (weak, strong)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(10), 1);
        spawn(w, C, ids.builder, 10);
        spawn(w, A, ids.warrior, 8);
        w.set_active_player(C);
        let weak = spawn(w, C, ids.archer, 11);
        w.edit_unit(weak, |u| u.hp = 50);
        let strong = spawn(w, C, ids.archer, 14);
        let north = w
            .state()
            .board()
            .geometry()
            .neighbor(plot(10), c6_core::Direction::NorthEast)
            .unwrap();
        w.move_unit(strong, north);
        let blocked = w
            .state()
            .board()
            .geometry()
            .neighbor(plot(10), c6_core::Direction::NorthWest)
            .unwrap();
        w.set_terrain(blocked, Terrain::Mountain, false);
        (weak, strong)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries();
    for id in [weak, strong] {
        assert_eq!(
            q.attack_origins(id, AttackMode::Ranged, plot(8), 1),
            [plot(10)]
        );
    }
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: strong,
            to: plot(10)
        })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = npc_order(&sim, &mut ai);
    assert!(matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==strong));
    sim.execute(C, cmd).unwrap();
}

#[test]
fn new_lethal_return_damage_cancels_a_queued_melee_exchange() {
    let ids = stock_rules().1;
    let (mut sim, unit) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        spawn(w, A, ids.warrior, 9);
        w.set_active_player(C);
        // A horseman retains its attack when it enters the warrior’s zone of control.
        spawn(w, C, ids.horseman, 11)
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) })
    );
    sim.execute(C, cmd).unwrap();
    assert!(
        matches!(npc_order(&sim,&mut resume(&ai)),Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==unit)
    );
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new())
        .edit_unit(unit, |u| u.hp = 1);
    let sim = Simulator::from_snapshot(s);
    assert!(!matches!(
        npc_order(&sim, &mut ai),
        Command::Combat(CombatOrder::Attack { .. })
    ));
}
