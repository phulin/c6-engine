use super::{field::tactical, npc_order};
use crate::*;
use PlayerKind::*;
use c6_ai::{
    MatchRunner, MatchSnapshot, NpcDriver,
    npc::{ActivationPhase, NpcOperation::*},
};
use c6_core::{CivicKind, TechKind, UnitKind};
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
            spawn(w, A, UnitKind::Catapult, 8);
            let id = spawn(w, C, UnitKind::Warrior, x);
            w.set_unit_hp(id, hp);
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
fn lethal_exposure_reserves_a_move_but_finishes_on_arrival_after_saved_retreat() {
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_war(C, A, true);
        w.set_active_player(C);
        spawn(w, A, UnitKind::Catapult, 8);
        spawn(w, A, UnitKind::Warrior, 18);
        let id = spawn(w, C, UnitKind::Warrior, 17);
        w.set_unit_hp(id, 10);
        w.set_unit_xp(id, 15);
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
    assert_eq!(cmd, Command::Movement(MovementOrder::FinishMoves { unit }));
    sim.execute(C, cmd).unwrap();
    let veteran = sim.state().units().get(unit).unwrap();
    assert!(veteran.movement.is_zero());
    assert_eq!(veteran.hp, 10);
    assert!(veteran.can_promote());
}

#[test]
fn safe_reserve_heals_before_another_unit_wanders() {
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Archer, 10);
        spawn(w, C, UnitKind::Warrior, 11);
        let id = spawn(w, C, UnitKind::Warrior, 13);
        w.set_unit_hp(id, 99);
        id
    });
    let mut ai = NpcDriver::new();
    let cmd = tactical(&mut sim, &mut ai);
    assert_eq!(cmd, Command::Movement(MovementOrder::FortifyUnit { unit }));
    sim.execute(C, cmd).unwrap();
    assert!(matches!(
        ai.decide(&sim).command(),
        Command::Movement(MovementOrder::MoveUnit { .. } | MovementOrder::MoveVia { .. })
    ));
}

#[test]
fn wounded_naval_team_releases_a_ship_outside_friendly_waters() {
    for promote in [false, true] {
        let (mut sim, ship) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 22);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(C, A, true);
            spawn(w, A, UnitKind::Catapult, 8);
            for x in 11..=16 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            let ship = spawn(w, C, UnitKind::Galley, 15);
            w.set_unit_hp(ship, 67);
            if promote {
                w.set_unit_xp(ship, 15);
            }
            ship
        });
        let mut ai = continuing(ship);
        let mut cmd = tactical(&mut sim, &mut ai);
        if promote {
            assert!(
                matches!(cmd, Command::Unit(UnitOrder::PromoteUnit {unit,..}) if unit == ship),
                "{cmd:?}"
            );
            sim.execute(C, cmd).unwrap();
            ai = NpcDriver::from_state(
                bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
            );
            cmd = tactical(&mut sim, &mut ai);
        } else {
            // RemoveUnit clears the controller but the deployment node still sees the ship.
            assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveVia{unit,..}|MovementOrder::MoveUnit{unit,..}) if unit==ship),
                "{cmd:?}"
            );
            while matches!(cmd,Command::Movement(MovementOrder::MoveVia{unit,..}|MovementOrder::MoveUnit{unit,..}) if unit==ship)
            {
                sim.execute(C, cmd).unwrap();
                cmd = tactical(&mut sim, &mut ai);
            }
        }
        assert!(
            !ai.state().seats[C.index()]
                .operations
                .iter()
                .any(|o| matches!(o,Relief{units,..} if units.contains(&ship))),
            "{promote} {cmd:?}"
        );
        assert!(sim.state().units().get(ship).is_some());
        assert!(
            !matches!(cmd,Command::Movement(MovementOrder::MoveVia{unit,..}|MovementOrder::MoveUnit{unit,..}) if unit==ship)
        );
    }
}

fn replay(s: MatchSnapshot, actor: PlayerId) -> (MatchSnapshot, Vec<Command>) {
    let policy = s.policy_rng;
    let mut live = MatchRunner::from_snapshot(s, vec![]);
    let mut commands = Vec::new();
    for _ in 0..64 {
        let save = live.snapshot();
        assert_eq!(save.policy_rng, policy);
        let mut copy = MatchRunner::from_snapshot(
            bincode::deserialize(&bincode::serialize(&save).unwrap()).unwrap(),
            vec![],
        );
        let decision = live.npc_driver.decide(&live.sim);
        let restored = copy.npc_driver.decide(&copy.sim);
        assert_eq!(decision, restored);
        assert_eq!(live.npc_driver.state(), copy.npc_driver.state());
        if decision.command() == &Command::EndTurn {
            return (live.snapshot(), commands);
        }
        commands.push(decision.command().clone());
        live.sim.execute_decision(actor, decision).unwrap();
        copy.sim.execute_decision(actor, restored).unwrap();
        assert_eq!(live.sim.state(), copy.sim.state());
    }
    panic!("unfinished {commands:?}")
}

#[test]
fn duel_military_replaces_first_guard_then_defense_claims_live_reserves_before_refit() {
    let mut runner = MatchRunner::new(
        Simulator::new_stock(c6_sim::MatchConfig {
            roster: c6_sim::Roster {
                leaders: &[Leader::Trajan, Leader::QinShiHuang],
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap(),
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
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.state.world_mut(&mut context);
        w.set_active_player(actor);
        // UpgradeUnits iterates recycled slots. Return the first slot
        // last so the city guard wins the equal-efficiency tie.
        for id in minor
            .units_in_slot_order()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            w.remove_unit(id);
        }
        let old = spawn_at(&mut w, actor, UnitKind::Slinger, home);
        let reserve = spawn_at(&mut w, actor, UnitKind::Slinger, station);
        spawn_at(&mut w, barb, UnitKind::Catapult, enemy);
        w.set_current_tech(actor, Some(TechKind::Rocketry));
        w.set_current_civic(actor, Some(CivicKind::ForeignTrade));
        w.grant_tech(actor, TechKind::Archery);
        // Leave the upgrade account funded after Economic handles
        // the opening city building request.
        w.set_gold(actor, 100_000);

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
        c6_sim::visibility::refresh_all(&mut w);
        let (end, commands) = replay(s, actor);
        assert!(
            commands.contains(&Command::Unit(UnitOrder::UpgradeUnit { unit: old })),
            "{actor:?} {commands:?}"
        );
        assert!(end.state.units().get(old).is_none());
        assert!(end.state.units().get(reserve).is_some());
        assert!(commands.iter().any(|c| matches!(c,Command::Combat(CombatOrder::Attack{attacker,..}) if *attacker==reserve)),"{actor:?} {commands:?}");
        // The upgrade creates a different unit at the center. The
        // reserve still has its one-turn bid through that occupied hex.
        // It cannot swap with a spent upgrade, but keeps the assignment.
        let roster = &end.npc_ai.seats[actor.index()].operations;
        assert!(
            roster
                .iter()
                .any(|op| matches!(op, Relief{home_plot,..} if *home_plot==home))
        );
        assert!(
            roster.iter().any(
                |op| matches!(op,Garrison{home_plot,unit} if *home_plot==home && *unit==reserve)
            ),
            "{actor:?} {commands:?} {:?}",
            end.npc_ai.seats[actor.index()].operations
        );
        assert!(
            end.npc_ai.seats[actor.index()]
                .operations
                .iter()
                .all(|op| !matches!(op,Garrison{unit,..} if *unit==old))
        );
    }
    assert_eq!(seen, [Identity::Ayutthaya, Identity::Zanzibar]);
}

#[test]
fn garrison_swap_retains_both_recruits_until_the_last_report_expires() {
    let (sim, (guard, slinger, siege)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(C, A, true);
        w.set_current_tech(C, Some(TechKind::Rocketry));
        w.set_current_civic(C, Some(CivicKind::ForeignTrade));
        w.set_gold(C, 0);
        (
            spawn(w, C, UnitKind::Warrior, 10),
            spawn(w, C, UnitKind::Slinger, 11),
            spawn(w, A, UnitKind::Catapult, 8),
        )
    });
    let mut driver = NpcDriver::new();
    npc_order(&sim, &mut driver);
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let turn = s.turn() + 1;
    let mut w = s.world_mut(&mut context);
    w.set_turn(turn);
    w.grant_tech(C, TechKind::Archery);
    let save = MatchSnapshot {
        state: s,
        npc_ai: driver.state().clone(),
        policy_rng: sim.state().rng().policy,
    };
    let (mut next, cmds) = replay(save, C);
    assert!(matches!(
        cmds[0],
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            ..
        })
    ));
    assert_eq!(
        cmds[1],
        Command::Movement(MovementOrder::SwapUnits {
            avoid_danger: false,
            unit: slinger,
            to: sim.state().units().get(guard).unwrap().plot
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
    next.state.world_mut(&mut context).remove_unit(siege);
    for age in 1..=3 {
        let mut w = next.state.world_mut(&mut context);
        w.set_turn(turn + age);
        for unit in [guard, slinger] {
            w.set_unit_movement(unit, w.unit(unit).movement_start);
            w.set_unit_acted(unit, false);
            w.set_unit_has_moved(unit, false);
        }
        if age == 3 {
            w.grant_tech(C, TechKind::Irrigation);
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

#[test]
fn garrison_fortifies_through_ten_advantage_counting_each_local_enemy_once() {
    for scout in [true, false] {
        let (sim, guard) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 22);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(C, A, true);
            let guard = spawn(w, C, UnitKind::Spearman, 10);
            spawn_at(w, C, UnitKind::Warrior, PlotId::new(2 * 24 + 10));
            spawn(w, A, UnitKind::Catapult, 9);
            if scout {
                spawn(w, A, UnitKind::Scout, 8);
            }
            guard
        });
        let (_, cmds) = replay(
            MatchSnapshot {
                state: sim.snapshot(),
                npc_ai: Default::default(),
                policy_rng: sim.state().rng().policy,
            },
            C,
        );
        // 25 + 20 against 25 + 10 or against 25 alone. Both members
        // can attack the catapult, but its strength is counted just once.
        assert_eq!(
            cmds.contains(&Command::Movement(MovementOrder::FortifyUnit {
                unit: guard
            })),
            scout,
            "{cmds:?}"
        );
    }
}

#[test]
fn existing_defense_lends_only_after_free_recruits_and_keeps_its_creation_priority() {
    for (population, original, loans) in [(1, false, true), (1, true, false), (5, true, true)] {
        let (sim, (capital, donor)) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 22);
            let capital = found(w, C, 7);
            let outpost = found(w, C, 16);
            // At request priority four, a more valuable home can borrow.
            // A second original capital with a population bonus wins
            // the value comparison but cannot block priority five.
            w.set_city_is_original_capital(outpost, original);
            w.set_city_population(outpost, 9);
            w.set_city_population(capital, population);
            w.set_active_player(C);
            w.set_war(C, A, true);
            spawn(w, A, UnitKind::Catapult, 6);
            spawn(w, A, UnitKind::Catapult, 17);
            spawn(w, C, UnitKind::Warrior, 7);
            let donor = spawn(w, C, UnitKind::Warrior, 16);
            (capital, donor)
        });
        let mut prior = c6_ai::npc::NpcAiState::default();
        prior.seat_mut(C).operations.push(Relief {
            home_plot: plot(16),
            threat: plot(17),
            units: vec![donor],
        });
        let mut ai = NpcDriver::from_state(prior);
        // Creation priority belongs to CityBuild after Economic. An
        // interrupted research preview has not yet started that tree.
        let mut activation = Simulator::from_snapshot(sim.snapshot());
        tactical(&mut activation, &mut ai);
        let expected = if loans { plot(7) } else { plot(16) };
        let assigned = |ai: &NpcDriver| {
            ai.state().seats[C.index()]
                .operations
                .iter()
                .find_map(|o| match o {
                    Garrison { home_plot, unit } if *unit == donor => Some(*home_plot),
                    Relief {
                        home_plot, units, ..
                    } if units.contains(&donor) => Some(*home_plot),
                    _ => None,
                })
        };
        assert_eq!(assigned(&ai), Some(expected));
        let mut state = sim.snapshot();
        let turn = state.turn() + 1;
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_turn(turn);
        w.set_city_population(capital, 5);
        npc_order(&Simulator::from_snapshot(state.clone()), &mut ai);
        assert_eq!(assigned(&ai), Some(expected));
        let mut w = state.world_mut(&mut context);
        w.set_turn(turn + 1);
        w.transfer_city(capital, A);
        npc_order(&Simulator::from_snapshot(state), &mut ai);
        assert_eq!(assigned(&ai), Some(plot(16)));
    }
}

#[test]
fn two_trees_replay_an_outside_guard_swap_without_lending_the_archer() {
    let (sim, (outside, first, second)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        found(w, C, 7);
        found(w, C, 17);
        w.set_active_player(C);
        w.set_war(C, A, true);
        spawn(w, A, UnitKind::Catapult, 8);
        spawn(w, A, UnitKind::Catapult, 16);
        let outside = spawn(w, C, UnitKind::Archer, 7);
        let first = spawn(w, C, UnitKind::Warrior, 6);
        spawn(w, C, UnitKind::Warrior, 5);
        spawn(w, C, UnitKind::Warrior, 4);
        let second = spawn(w, C, UnitKind::Archer, 17);
        (outside, first, second)
    });
    // The incumbent belongs to the second operation. It blocks placement
    // but its ranged rating is absent from the first team's comparison.
    let mut npc_ai = c6_ai::npc::NpcAiState::default();
    npc_ai.seat_mut(C).operations.push(Relief {
        home_plot: plot(17),
        threat: plot(16),
        units: vec![outside, second],
    });
    let (result, cmds) = replay(
        MatchSnapshot {
            state: sim.snapshot(),
            npc_ai,
            policy_rng: sim.state().rng().policy,
        },
        C,
    );
    let swap = Command::Movement(MovementOrder::SwapUnits {
        avoid_danger: false,
        unit: first,
        to: sim.state().units().get(outside).unwrap().plot,
    });
    assert_eq!(
        cmds.iter().filter(|&cmd| *cmd == swap).count(),
        1,
        "{cmds:?}"
    );
    let ops = &result.npc_ai.seats[C.index()].operations;
    assert!(ops.iter().any(
        |o| matches!(o,Relief{home_plot,units,..} if *home_plot==plot(17)&&units.contains(&outside))
    ));
    assert!(
        ops.iter()
            .any(|o| matches!(o,Garrison{home_plot,unit} if *home_plot==plot(7)&&*unit==first))
    );
}
