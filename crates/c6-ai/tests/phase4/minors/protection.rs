use super::{field::tactical, npc_order};
use crate::*;
use PlayerKind::*;
use c6_ai::{
    MatchRunner, MatchSnapshot, NpcDriver,
    npc::{ActivationPhase, NpcOperation::*},
};
use c6_rules::{CityState as Identity, Leader};

fn continuing(unit: UnitId) -> NpcDriver {
    let mut state = c6_ai::npc::NpcAiState::default();
    state.seat_mut(C).operations.push(Relief {
        home_plot: plot(10),
        threat: plot(8),
        units: vec![unit],
    });
    NpcDriver::from_state(state)
}

#[test]
fn protection_requires_a_continuing_team_five_hexes_and_thirty_three_damage() {
    let i = stock_rules().1;
    for (x, hp, prior, rest) in [
        (15, 67, true, true),
        (15, 68, true, false),
        (14, 67, true, false),
        (15, 67, false, false),
    ] {
        let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 22);
            found(w, C, 10);
            w.set_war(C, A, true);
            w.set_active_player(C);
            spawn(w, A, i.catapult, 8);
            let id = spawn(w, C, i.warrior, x);
            w.edit_unit(id, |u| u.hp = hp);
            id
        });
        let mut driver = if prior {
            continuing(unit)
        } else {
            NpcDriver::new()
        };
        let cmd = tactical(&mut sim, &mut driver);
        assert_eq!(
            cmd == Command::Movement(MovementOrder::FortifyUnit { unit }),
            rest,
            "{x} {hp} {prior} {cmd:?}"
        );
        assert_eq!(
            driver.state().seats[C.index()].activation.phase(),
            ActivationPhase::Economy
        );
        sim.execute(C, cmd).unwrap();
        if rest {
            sim.execute(C, Command::EndTurn).unwrap();
            assert!(sim.state().units().get(unit).unwrap().hp > hp);
        }
    }
}

#[test]
fn lethal_exposure_reserves_a_move_and_promotes_after_saved_retreat() {
    let i = stock_rules().1;
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_war(C, A, true);
        w.set_active_player(C);
        spawn(w, A, i.catapult, 8);
        spawn(w, A, i.warrior, 18);
        let id = spawn(w, C, i.warrior, 17);
        w.edit_unit(id, |u| {
            u.hp = 10;
            u.xp = 15;
        });
        id
    });
    let mut driver = continuing(unit);
    let cmd = tactical(&mut sim, &mut driver);
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit:id,..}) if id==unit),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(
        sim.state().units().get(unit).unwrap().movement,
        MovementPoints::ONE
    );
    let mut copy = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    );
    let cmd = npc_order(&sim, &mut driver);
    assert_eq!(cmd, npc_order(&sim, &mut copy));
    assert!(
        matches!(cmd,Command::Unit(UnitOrder::PromoteUnit{unit:id,..}) if id==unit),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().units().get(unit).unwrap().hp > 10);
}

#[test]
fn safe_reserve_heals_before_another_unit_wanders() {
    let i = stock_rules().1;
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_active_player(C);
        spawn(w, C, i.archer, 10);
        spawn(w, C, i.warrior, 11);
        let id = spawn(w, C, i.warrior, 13);
        w.edit_unit(id, |u| u.hp = 99);
        id
    });
    let mut ai = NpcDriver::new();
    let cmd = tactical(&mut sim, &mut ai);
    assert_eq!(cmd, Command::Movement(MovementOrder::FortifyUnit { unit }));
    sim.execute(C, cmd).unwrap();
    assert!(matches!(
        npc_order(&sim, &mut ai),
        Command::Movement(MovementOrder::MoveUnit { .. } | MovementOrder::MoveVia { .. })
    ));
}

#[test]
fn wounded_naval_team_releases_a_ship_outside_friendly_waters() {
    let i = stock_rules().1;
    let (mut sim, ship) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(C, A, true);
        spawn(w, A, i.catapult, 8);
        for x in 11..=16 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let ship = spawn(w, C, i.galley, 15);
        w.edit_unit(ship, |u| u.hp = 67);
        ship
    });
    let mut ai = continuing(ship);
    let cmd = tactical(&mut sim, &mut ai);
    assert!(
        !ai.state().seats[C.index()]
            .operations
            .iter()
            .any(|o| matches!(o,Relief{units,..} if units.contains(&ship)))
    );
    assert!(sim.state().units().get(ship).is_some());
    assert!(
        !matches!(cmd,Command::Movement(MovementOrder::MoveVia{unit,..}|MovementOrder::MoveUnit{unit,..}) if unit==ship)
    );
}

fn replay(s: MatchSnapshot, actor: PlayerId) -> (MatchSnapshot, Vec<Command>) {
    let mut live = MatchRunner::from_snapshot(s.clone(), vec![], true);
    let mut rng = s.policy_rng;
    let mut commands = Vec::new();
    for _ in 0..64 {
        let mut save = live.snapshot();
        save.policy_rng = rng;
        let mut copy = MatchRunner::from_snapshot(
            bincode::deserialize(&bincode::serialize(&save).unwrap()).unwrap(),
            vec![],
            true,
        );
        let mut rng2 = copy.snapshot().policy_rng;
        let cmd = live.npc_driver.choose_command(
            &PlayerView::from_simulator(&live.sim, actor).unwrap(),
            &mut rng,
        );
        assert_eq!(
            cmd,
            copy.npc_driver.choose_command(
                &PlayerView::from_simulator(&copy.sim, actor).unwrap(),
                &mut rng2
            )
        );
        assert_eq!(rng, rng2);
        assert_eq!(live.npc_driver.state(), copy.npc_driver.state());
        if cmd == Command::EndTurn {
            let mut result = live.snapshot();
            result.policy_rng = rng;
            return (result, commands);
        }
        live.sim.execute(actor, cmd.clone()).unwrap();
        copy.sim.execute(actor, cmd.clone()).unwrap();
        assert_eq!(live.sim.state(), copy.sim.state());
        commands.push(cmd);
    }
    panic!("unfinished {commands:?}")
}

#[test]
fn duel_military_replaces_first_guard_then_defense_claims_live_reserves_before_refit() {
    let mut runner = MatchRunner::new(
        Simulator::new_stock_with_leaders(
            Default::default(),
            &[Leader::Trajan, Leader::QinShiHuang],
        ),
        vec![],
    );
    runner.run_until(2).unwrap();
    let base = runner.snapshot();
    let barb = base
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == Barbarian)
        .unwrap()
        .0;
    let mut seen = vec![];
    let i = stock_rules().1;
    for (actor, minor) in base
        .state
        .players()
        .iter()
        .filter(|(_, p)| p.kind == CityState)
    {
        seen.push(minor.city_state.unwrap());
        let mut s = base.clone();
        let home = s.state.cities().get(minor.capital).unwrap().plot;
        let view = PlayerView::from_simulator(&runner.sim, actor).unwrap();
        let (station, enemy) = view
            .ring(home, 1)
            .filter_map(|p| {
                let t = s.state.board().terrain(p);
                (!t.is_water()
                    && t != Terrain::Mountain
                    && s.state.board().district(p).is_none()
                    && !s
                        .state
                        .units()
                        .iter()
                        .any(|(_, u)| u.owner != actor && u.plot == p))
                .then_some(p)
            })
            .find_map(|p| {
                view.ring(home, 1)
                    .find(|&q| {
                        q != p
                            && view.distance(p, q) == 1
                            && !s.state.board().terrain(q).is_water()
                            && s.state.board().terrain(q) != Terrain::Mountain
                            && !s
                                .state
                                .units()
                                .iter()
                                .any(|(_, u)| u.owner != actor && u.plot == q)
                    })
                    .map(|q| (p, q))
            })
            .unwrap();
        let mut log = DeltaLog::new();
        let mut w = s.state.world_mut(&mut log);
        w.set_active_player(actor);
        for &id in &minor.units {
            w.remove_unit(id);
        }
        let old = spawn_at(&mut w, actor, i.slinger, home);
        let reserve = spawn_at(&mut w, actor, i.slinger, station);
        spawn_at(&mut w, barb, i.catapult, enemy);
        let mut p = w.player_mut(actor).unwrap();
        p.set_current_tech(Some(i.rocketry));
        p.set_current_civic(Some(i.c_foreign_trade));
        p.insert_tech(i.archery);
        p.set_gold(50_000);
        drop(p);
        s.npc_ai.seat_mut(actor).operations = vec![
            Garrison {
                home_plot: home,
                unit: old,
            },
            Relief {
                home_plot: home,
                threat: enemy,
                units: vec![],
            },
        ];
        let mut rt = SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
        let (end, commands) = replay(s, actor);
        assert!(
            commands.contains(&Command::Unit(UnitOrder::UpgradeUnit { unit: old })),
            "{actor:?} {commands:?}"
        );
        assert!(end.state.units().get(old).is_none());
        assert!(end.state.units().get(reserve).is_some());
        assert!(commands.iter().any(|c| matches!(c,Command::Combat(CombatOrder::Attack{attacker,..}) if *attacker==reserve)),"{actor:?} {commands:?}");
        assert!(
            end.npc_ai.seats[actor.index()]
                .operations
                .iter()
                .any(|op| matches!(op,Relief{units,..} if units.contains(&reserve)))
        );
        assert!(
            end.npc_ai.seats[actor.index()]
                .operations
                .iter()
                .all(|op| !matches!(op,Garrison{unit,..} if *unit==old))
        );
    }
    assert_eq!(seen, [Identity::MohenjoDaro, Identity::Bologna]);
}

#[test]
fn garrison_swap_retains_both_recruits_until_the_last_report_expires() {
    let i = stock_rules().1;
    let (sim, (guard, slinger, siege)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(C, A, true);
        let mut p = w.player_mut(C).unwrap();
        p.set_current_tech(Some(i.rocketry));
        p.set_current_civic(Some(i.c_foreign_trade));
        p.set_gold(0);
        (
            spawn(w, C, i.warrior, 10),
            spawn(w, C, i.slinger, 11),
            spawn(w, A, i.catapult, 8),
        )
    });
    let mut driver = NpcDriver::new();
    npc_order(&sim, &mut driver);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let turn = s.turn() + 1;
    let mut w = s.world_mut(&mut log);
    w.set_turn(turn);
    w.player_mut(C).unwrap().insert_tech(i.archery);
    let save = MatchSnapshot {
        state: s,
        npc_ai: driver.state().clone(),
        policy_rng: sim.state().rng().policy,
    };
    let (mut next, cmds) = replay(save, C);
    assert_eq!(
        cmds[0],
        Command::Movement(MovementOrder::SwapUnits {
            first: slinger,
            second: guard
        })
    );
    assert_eq!(next.state.units().get(slinger).unwrap().plot, plot(10));
    assert_eq!(next.state.units().get(guard).unwrap().plot, plot(11));
    // A broke triggered Upgrade Units tree would delete this slinger
    // if the higher-priority operation hadn't held both units.
    assert!(
        next.npc_ai.seats[C.index()]
            .operations
            .iter()
            .any(|op| matches!(op,Relief{units,..} if units.contains(&guard)))
    );
    next.state.world_mut(&mut log).remove_unit(siege);
    for age in 1..=3 {
        let mut w = next.state.world_mut(&mut log);
        w.set_turn(turn + age);
        for unit in [guard, slinger] {
            w.edit_unit(unit, |u| {
                u.movement = u.movement_start;
                u.acted_this_turn = false;
                u.has_moved = false;
            });
        }
        if age == 3 {
            w.player_mut(C).unwrap().insert_tech(i.irrigation);
        }
        let (end, commands) = replay(next, C);
        assert_eq!(
            end.npc_ai.seats[C.index()]
                .operations
                .iter()
                .any(|op| matches!(op, Relief { .. })),
            age < 3
        );
        assert_eq!(
            commands.contains(&Command::Unit(UnitOrder::Delete { unit: slinger })),
            age == 3,
            "{age} {commands:?}"
        );
        next = end;
    }
}
