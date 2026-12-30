use super::npc_order;
use crate::*;
use PlayerKind::*;
use c6_ai::{
    MatchRunner, MatchSnapshot, NpcDriver,
    npc::{NpcOperation::*, TacticalOrder},
};
use c6_core::UnitKind;
use c6_rules::{CityState as Identity, Leader};
use c6_sim::DiplomacyOrder;

fn roster(ai: &NpcDriver, actor: PlayerId) -> Vec<UnitId> {
    let mut roster = Vec::new();
    for op in &ai.state().seats[actor.index()].operations {
        match op {
            Garrison { unit, .. } => roster.push(*unit),
            Relief { units, .. } => roster.extend(units),
            _ => {}
        }
    }
    roster.sort();
    roster
}

#[test]
fn defense_caps_each_team_separately_and_retains_recruits_until_the_threat_ends() {
    for coastal in [false, true] {
        let (sim, (guard, near, third, ships, enemy)) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 22);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(A, C, true);
            for x in if coastal { 11..=21 } else { 12..=21 } {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            let guard = spawn(w, C, UnitKind::Warrior, 10);
            let near = spawn(w, C, UnitKind::Warrior, 9);
            let third = spawn(w, C, UnitKind::Warrior, 7);
            spawn(w, C, UnitKind::Warrior, 6);
            let ships = [13, 12, 14, 15].map(|x| spawn(w, C, UnitKind::Galley, x));
            let enemy = spawn(w, A, UnitKind::Catapult, 8);
            (guard, near, third, ships, enemy)
        });
        let mut ai = NpcDriver::new();
        npc_order(&sim, &mut ai);
        // Catapult's bombard bonus triggers the review. Only 25 melee
        // counts toward the operation, plus the minor's trained maximum.
        let mut expected = vec![guard, near, third];
        if coastal {
            expected.extend(&ships[..2]);
        }
        assert_eq!(roster(&ai, C), expected);
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let turn = s.turn();
        let mut w = s.world_mut(&mut context);
        w.set_turn(turn + 1);
        w.edit_unit(enemy, |u| u.hp = 1);
        let upgrade = stock_rules().unit(UnitKind::Warrior).obsolete_tech.unwrap();
        w.edit_player_facts(C, |facts| facts.techs.insert(upgrade.index()));
        let next = Simulator::from_snapshot(s);
        npc_order(&next, &mut ai);
        assert_eq!(roster(&ai, C), expected);
        let mut s = next.snapshot();
        let mut w = s.world_mut(&mut context);
        w.remove_unit(near);
        w.set_turn(turn + 2);
        let next = Simulator::from_snapshot(s);
        npc_order(&next, &mut ai);
        expected.retain(|&id| id != near);
        assert_eq!(roster(&ai, C), expected);
        let mut s = next.snapshot();
        let mut w = s.world_mut(&mut context);
        w.remove_unit(enemy);
        for offset in 3..=5 {
            s.world_mut(&mut context).set_turn(turn + offset);
            npc_order(&Simulator::from_snapshot(s.clone()), &mut ai);
        }
        assert!(
            !ai.state().seats[C.index()]
                .operations
                .iter()
                .any(|o| matches!(o, Relief { .. }))
        );
    }
}

#[test]
fn distant_siege_triggers_defense_but_only_local_wartime_strength_increases_the_budget() {
    let (sim, (guard, scout)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        let scout = spawn(w, C, UnitKind::Scout, 9);
        spawn(w, C, UnitKind::Warrior, 7);
        spawn(w, A, UnitKind::Catapult, 6);
        spawn(w, B, UnitKind::Musketman, 11);
        (guard, scout)
    });
    let mut ai = NpcDriver::new();
    npc_order(&sim, &mut ai);
    assert_eq!(roster(&ai, C), [guard, scout]);
    assert!(
        matches!(ai.state().seats[C.index()].operations.iter().find(|o| matches!(o,Relief{..})),
        Some(Relief{threat,..}) if *threat==plot(6))
    );
}

fn restore(s: MatchSnapshot) -> MatchRunner {
    MatchRunner::from_snapshot(
        bincode::deserialize(&bincode::serialize(&s).unwrap()).unwrap(),
        vec![],
    )
}

#[test]
fn duel_defense_replays_mid_operation_then_both_levies_recall_to_new_ids() {
    let sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let mut game = MatchRunner::new(sim, vec![]);
    game.run_until(2).unwrap();
    let seed = game.snapshot();
    let minors = seed
        .state
        .players()
        .iter()
        .filter_map(|(id, p)| p.city_state.map(|name| (id, name)))
        .collect::<Vec<_>>();
    assert_eq!(
        minors.iter().map(|&(_, name)| name).collect::<Vec<_>>(),
        [Identity::Ayutthaya, Identity::Zanzibar]
    );
    let barb = seed
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == Barbarian)
        .unwrap()
        .0;
    for (actor, _) in minors {
        let mut s = seed.clone();
        let home = s
            .state
            .cities()
            .get(s.state.players().get(actor).unwrap().capital)
            .unwrap()
            .plot;
        let v = PlayerView::from_simulator(&game.sim, actor).unwrap();
        let mut plots = v
            .plots_within(home, 3)
            .filter_map(|(p, d)| {
                let t = s.state.board().terrain(p);
                (d > 0
                    && !t.is_water()
                    && t != Terrain::Mountain
                    && s.state.board().district(p).is_none()
                    && !s.state.units().iter().any(|(_, u)| u.plot == p))
                .then_some((d, p))
            })
            .collect::<Vec<_>>();
        plots.sort();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.state.world_mut(&mut context);
        w.set_active_player(actor);
        w.set_met(A, actor);
        w.set_met(B, actor);
        w.add_envoys(A, actor, 3);
        w.add_envoys(B, actor, 2);
        w.edit_player(A, |player| player.set_gold(500000));
        w.edit_player(B, |player| player.set_envoys_available(2));
        spawn_at(&mut w, barb, UnitKind::Catapult, plots[0].1);
        spawn_at(&mut w, barb, UnitKind::Musketman, plots[1].1);
        spawn_at(&mut w, actor, UnitKind::Archer, plots[2].1);
        spawn_at(&mut w, actor, UnitKind::Warrior, plots[3].1);
        c6_sim::visibility::refresh_all(&mut w);
        let mut live = restore(s);
        let policy = live.snapshot().policy_rng;
        let turn = live.sim.state().turn();
        for _ in 0..32 {
            let decision = live.npc_driver.decide(&live.sim);
            assert_ne!(decision.command(), &Command::EndTurn);
            let engaged = matches!(
                decision.command(),
                Command::Movement(_) | Command::Combat(_)
            );
            live.sim.execute_decision(actor, decision).unwrap();
            if engaged {
                break;
            }
        }
        let old = roster(&live.npc_driver, actor);
        assert!(old.len() >= 2, "{old:?}");
        let save = live.snapshot();
        assert_eq!(save.policy_rng, policy);
        let mut live = MatchRunner::from_snapshot(save.clone(), vec![]);
        let mut copy = restore(save);
        let mut commands = Vec::new();
        let mut replay = Vec::new();
        crate::offline::drive(&mut live, turn, |id, _, decision, forced| {
            let cmd = decision.command();
            assert!(!forced);
            commands.push((id, cmd.clone()))
        })
        .unwrap();
        crate::offline::drive(&mut copy, turn, |id, _, decision, forced| {
            let cmd = decision.command();
            assert!(!forced);
            replay.push((id, cmd.clone()))
        })
        .unwrap();
        assert_eq!(commands, replay);
        assert_eq!(live.snapshot(), copy.snapshot());
        live.sim
            .execute(
                A,
                Command::Diplomacy(DiplomacyOrder::Levy { city_state: actor }),
            )
            .unwrap();
        let mut live = restore(live.snapshot());
        let v = PlayerView::from_simulator(&live.sim, actor).unwrap();
        let ops = &live.npc_driver.state().seats[actor.index()].operations;
        assert!(
            old.iter()
                .all(|&id| TacticalOrder::for_unit(&v, ops, id).is_none())
        );
        let levy = live.sim.state().diplomacy().levies()[0].units.clone();
        live.sim.execute(A, Command::EndTurn).unwrap();
        for _ in 0..2 {
            live.sim
                .execute(
                    B,
                    Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: actor }),
                )
                .unwrap();
        }
        assert_eq!(live.sim.state().suzerain(actor), Some(B));
        assert!(live.sim.state().diplomacy().levies().is_empty());
        let returned = live.sim.state().players().get(actor).unwrap().units.clone();
        assert!(returned.len() >= levy.len());
        assert!(
            returned
                .iter()
                .all(|id| !old.contains(id) && !levy.contains(id))
        );
        let mut live = restore(live.snapshot());
        live.run_until(turn + 1).unwrap();
        let renewed = roster(&live.npc_driver, actor);
        assert!(
            renewed.iter().any(|id| returned.contains(id)),
            "{renewed:?}"
        );
        assert!(
            renewed
                .iter()
                .all(|id| !old.contains(id) && !levy.contains(id))
        );
    }
}

#[test]
fn defense_replaces_a_casualty_without_replacing_a_surviving_distant_recruit() {
    let (sim, (guard, first, second)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        let first = spawn(w, C, UnitKind::Warrior, 13);
        let second = spawn(w, C, UnitKind::Warrior, 7);
        let enemy = spawn(w, A, UnitKind::Catapult, 8);
        // Half damage subtracts five from the enemy's observed strength.
        // At 99 damage the guard still contributes its full weapon rating.
        w.edit_unit(enemy, |u| u.hp = 50);
        w.edit_unit(guard, |u| u.hp = 1);
        spawn(w, C, UnitKind::Warrior, 15);
        (guard, first, second)
    });
    let mut ai = NpcDriver::new();
    npc_order(&sim, &mut ai);
    assert_eq!(roster(&ai, C), [guard, first, second]);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let turn = state.turn();
    let mut w = state.world_mut(&mut context);
    let new = spawn(&mut w, C, UnitKind::Archer, 11);
    w.set_turn(turn + 1);
    npc_order(&Simulator::from_snapshot(state.clone()), &mut ai);
    assert_eq!(roster(&ai, C), [guard, first, second]);
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn + 2);
    w.remove_unit(first);
    npc_order(&Simulator::from_snapshot(state), &mut ai);
    assert_eq!(roster(&ai, C), [guard, second, new]);
    assert!(
        ai.state().seats[C.index()]
            .operations
            .iter()
            .any(|o| matches!(o,Garrison{unit,..} if *unit==new))
    );
}
