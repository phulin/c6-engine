use super::*;
use PlayerKind::{CityState, FreeCities, Major};
use c6_ai::NpcDriver;
use c6_core::UnitKind;
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::state::entities::FreeCity;

fn restore(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

#[test]
fn threatened_first_approach_replans_the_shared_entry_after_capture() {
    for (pressure, continuing, expected) in [(true, false, 2), (false, false, 1), (true, true, 1)] {
        let (sim, victims) = scenario(&[Major, Major, FreeCities], |w| {
            found(w, A, 2);
            found(w, B, 22);
            let home = found(w, C, 16);
            w.set_active_player(A);
            w.edit_city(home, |c| {
                c.identity.independent = Some(Box::new(FreeCity::default()))
            });
            if pressure {
                w.set_war(A, B, true);
                spawn(w, B, UnitKind::Catapult, 3);
            }
            // Separate the targets with a ridge. Otherwise each captured
            // tile is also a second-turn approach to the other builder.
            // Both attackers can enter either pocket this turn via 82.
            let units = vec![
                spawn(w, C, UnitKind::Warrior, 9),
                spawn(w, C, UnitKind::Horseman, 8),
            ];
            for p in [34, 35, 58, 60, 83, 106, 108, 130, 131] {
                w.set_terrain(PlotId::new(p), Terrain::Mountain, false);
            }
            let victims = [
                spawn_at(w, A, UnitKind::Builder, PlotId::new(59)),
                spawn_at(w, A, UnitKind::Builder, PlotId::new(107)),
            ];
            w.record_aggressor(plot(16), A);
            if continuing {
                w.edit_city(home, |c| {
                    c.identity
                        .independent
                        .as_mut()
                        .unwrap()
                        .retaliation
                        .as_mut()
                        .unwrap()
                        .members = Some(units)
                });
            }
            victims
        });
        let mut ai = NpcDriver::new();

        let v = PlayerView::from_simulator(&sim, A).unwrap();
        ai.observe_major(&v);
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        // Switching to the opposite pressure after activation must not
        // affect the condition, even if deactivation updates sightings.
        w.set_war(A, B, !pressure);
        if !pressure {
            spawn(&mut w, B, UnitKind::Catapult, 3);
        }
        let changed = Simulator::from_snapshot(state);
        ai.finish_major(&PlayerView::from_simulator(&changed, A).unwrap());
        let mut state = changed.snapshot();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(C);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        {
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            let mut q = v.spatial_queries();
            for (id, _) in v.owned_units() {
                for target in [PlotId::new(59), PlotId::new(107)] {
                    let entries =
                        q.planned_positions(id, c6_rules::AttackMode::Melee, target, true);
                    assert!(
                        entries.iter().any(|pos| pos.turn == 1),
                        "{id:?} {target:?} {entries:?}"
                    );
                    assert!(entries.iter().all(|pos| pos.plot == plot(10)));
                }
            }
        }
        let mut commands = Vec::new();
        for _ in 0..36 {
            let mut copy = restore(&ai);

            let decision = ai.decide(&sim);
            let cmd = decision.command().clone();
            assert_eq!(decision, copy.decide(&sim));
            assert_eq!(ai.state(), copy.state());
            if cmd == Command::EndTurn {
                break;
            }
            commands.push(cmd);
            sim.execute_decision(C, decision).unwrap();
        }
        let taken = victims
            .iter()
            .filter(|&&id| sim.state().units().get(id).is_none())
            .count();
        assert_eq!(taken, expected, "{pressure} {continuing} {commands:?}");
    }
}

#[test]
fn later_revelation_and_restored_strike_do_not_restart_city_tree() {
    for kind in [FreeCities, CityState] {
        let (mut sim, (city, first)) = scenario(&[Major, Major, kind], |w| {
            found(w, A, 2);
            found(w, B, 22);
            let city = found(w, C, 10);
            w.set_active_player(C);
            w.set_war(A, C, true);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 100;
                c.strikes_remaining = 1;
                if kind == FreeCities {
                    c.identity.independent = Some(Box::new(FreeCity::default()));
                }
            });
            let unit = spawn(w, A, UnitKind::Warrior, 11);
            w.edit_unit(unit, |u| u.hp = 1);
            (city, unit)
        });
        let mut ai = NpcDriver::new();
        for _ in 0..30 {
            let cmd = npc_order(&sim, &mut ai);
            assert_ne!(cmd, Command::EndTurn);
            let strike = cmd == Command::Combat(CombatOrder::Strike(StrikeSite::City(city), first));
            sim.execute(C, cmd).unwrap();
            if strike {
                break;
            }
        }
        assert!(sim.state().units().get(first).is_none());
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.edit_city(city, |c| c.strikes_remaining = 1);
        let next = spawn(&mut w, A, UnitKind::Warrior, 9);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        assert!(
            PlayerView::from_simulator(&sim, C)
                .unwrap()
                .iter_site_strikes(StrikeSite::City(city))
                .any(|id| id == next)
        );
        let mut replay = restore(&ai);
        for _ in 0..50 {
            let cmd = npc_order(&sim, &mut ai);
            assert_eq!(cmd, npc_order(&sim, &mut replay));
            assert!(!matches!(
                cmd,
                Command::Combat(CombatOrder::Strike(StrikeSite::City(_), _))
            ));
            if cmd == Command::EndTurn {
                break;
            }
            sim.execute(C, cmd).unwrap();
        }
        assert_eq!(ai.state(), replay.state());
    }
}

#[test]
fn transfer_ends_the_city_tree_even_when_reacquired_before_the_next_command() {
    let (mut sim, (city, fort, victim)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        let city = found(w, C, 10);
        let center = w.state().board().district(plot(10)).unwrap();
        let template = *w.state().districts().get(center).unwrap();
        let fort = w.insert_district(c6_sim::state::District {
            city,
            kind: c6_core::DistrictKind::Encampment,
            plot: plot(9),
            hp: 100,
            max_hp: 100,
            outer_max_hp: 100,
            outer_hp: 100,
            strikes_remaining: 1,
            ..template
        });
        w.edit_city(city, |c| {
            c.outer_max_hp = 100;
            c.strikes_remaining = 1;
            c.outer_hp = 100;
        });
        w.set_war(C, A, true);
        let victim = spawn(w, A, UnitKind::Warrior, 8);
        let first = spawn(w, A, UnitKind::Warrior, 11);
        w.edit_unit(first, |u| u.hp = 1);
        w.set_active_player(C);
        (city, fort, victim)
    });
    let mut ai = NpcDriver::new();
    let first = super::field::tactical(&mut sim, &mut ai);
    assert!(matches!(
        first,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(_), _))
    ));
    sim.execute(C, first).unwrap();
    let mut copy = restore(&ai);
    assert_eq!(
        npc_order(&sim, &mut ai),
        Command::Combat(CombatOrder::Strike(StrikeSite::District(fort), victim))
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.transfer_city(city, B);
    w.transfer_city(city, C);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert!(
        PlayerView::from_simulator(&sim, C)
            .unwrap()
            .iter_site_strikes(StrikeSite::District(fort))
            .any(|id| id == victim)
    );
    for _ in 0..32 {
        let cmd = npc_order(&sim, &mut copy);
        assert!(!matches!(
            cmd,
            Command::Combat(CombatOrder::Strike(StrikeSite::District(_), _))
        ));
        if cmd == Command::EndTurn {
            return;
        }
        sim.execute(C, cmd).unwrap();
    }
    panic!("transferred controller did not finish");
}

#[test]
fn free_city_assault_finishes_before_the_home_battery_is_visited() {
    let (mut sim, (city, captive, enemy)) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 2);
        found(w, B, 22);
        let city = found(w, C, 15);
        w.set_active_player(C);
        w.edit_city(city, |c| {
            c.identity.independent = Some(Box::new(FreeCity::default()));
            c.outer_hp = 100;
            c.outer_max_hp = 100;
            c.strikes_remaining = 1;
        });
        let enemy = spawn(w, A, UnitKind::Warrior, 16);
        let captive = spawn(w, A, UnitKind::Builder, 8);
        spawn(w, C, UnitKind::Warrior, 9);
        spawn(w, C, UnitKind::Warrior, 10);
        w.record_aggressor(plot(15), A);
        (city, captive, enemy)
    });
    let mut ai = NpcDriver::new();
    for _ in 0..32 {
        let cmd = npc_order(&sim, &mut ai);
        assert_ne!(cmd, Command::EndTurn);
        if matches!(
            cmd,
            Command::Combat(CombatOrder::Strike(StrikeSite::City(_), _))
        ) {
            assert!(sim.state().units().get(captive).is_none());
            assert_eq!(
                cmd,
                Command::Combat(CombatOrder::Strike(StrikeSite::City(city), enemy))
            );
            return;
        }
        sim.execute(C, cmd).unwrap();
        ai = restore(&ai);
    }
    panic!("home did not fire");
}
