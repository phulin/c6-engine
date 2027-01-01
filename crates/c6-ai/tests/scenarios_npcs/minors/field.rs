use super::npc_order;
use crate::*;
use PlayerKind::*;
use c6_ai::NpcDriver;
use c6_core::UnitKind;
use c6_rules::MilitaryFormation;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

pub(super) fn tactical(sim: &mut Simulator, ai: &mut NpcDriver) -> Command {
    let decision = tactical_decision(sim, ai);
    assert!(!decision.has_draws(), "{decision:?}");
    decision.command().clone()
}

pub(super) fn tactical_decision(sim: &mut Simulator, ai: &mut NpcDriver) -> c6_sim::Decision {
    for _ in 0..16 {
        let decision = ai.decide_from_view(&PlayerView::from_simulator(sim, C).unwrap());
        if !matches!(
            decision.command(),
            Command::Progression(_) | Command::City(_)
        ) {
            return decision;
        }
        sim.execute_decision(C, decision).unwrap();
    }
    panic!("outstanding research or production command");
}

#[test]
fn fortify_and_skip_preserve_activity_and_only_resting_guards_heal() {
    for acted in [false, true] {
        for skip in [false, true] {
            let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
                found(w, A, 1);
                found(w, B, 21);
                found(w, C, 10);
                w.set_active_player(C);
                let uid = spawn(w, C, UnitKind::Warrior, 10);
                w.set_unit_hp(uid, 60);
                w.set_unit_acted(uid, acted);
                w.set_unit_eligible_to_heal(uid, !acted);
                uid
            });
            let mut ai = NpcDriver::new();
            let cmd = tactical(&mut sim, &mut ai);
            assert_eq!(cmd, Command::Movement(MovementOrder::FortifyUnit { unit }));
            sim.execute(
                C,
                if skip {
                    Command::Movement(MovementOrder::SkipUnit { unit })
                } else {
                    cmd
                },
            )
            .unwrap();
            assert_eq!(
                sim.state().units().get(unit).unwrap().acted_this_turn,
                acted
            );
            sim.execute(C, Command::EndTurn).unwrap();
            assert_eq!(sim.state().units().get(unit).unwrap().hp > 60, !acted);
        }
    }
}

#[test]
fn overlapping_archer_reach_contributes_once_and_defensible_home_is_safe() {
    let rules = stock_rules();
    let (sim, _) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        spawn(w, A, UnitKind::Archer, 8);
        spawn(w, A, UnitKind::Warrior, 2);
    });
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = view.spatial_queries(Default::default());
    let mut values = q.observed_influence();
    assert_eq!(
        values[plot(9).index()],
        rules.unit(UnitKind::Archer).ranged as u16
    );
    assert_eq!(values[plot(10).index()], 0);
    assert_eq!(values[plot(2).index()], 0);
    let expected = values.clone();
    q.observed_influence_into(&mut values);
    assert_eq!(values, expected);
}

#[test]
fn unassigned_ram_does_not_preempt_a_promotion() {
    let r = stock_rules();
    let (mut sim, (guard, charge)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_xp(guard, 15);
        spawn(w, C, UnitKind::Warrior, 11);
        let unlock = r
            .civics
            .iter()
            .find(|c| c.unlocks_formation == Some(MilitaryFormation::Corps))
            .unwrap()
            .kind;
        w.grant_civic(C, unlock);
        (guard, spawn(w, C, UnitKind::BatteringRam, 10))
    });
    let mut ai = NpcDriver::new();
    let cmd = tactical(&mut sim, &mut ai);
    assert!(sim.state().units().get(charge).unwrap().escort.is_none());
    assert!(
        matches!(cmd,Command::Unit(UnitOrder::PromoteUnit{unit,..}) if unit==guard),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn merge_unlocked_singles_and_wander_in_slot_order_including_the_defender() {
    let r = stock_rules();
    for merge in [true, false] {
        let (mut sim, (guard, reserve)) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            if merge {
                let unlock = r
                    .civics
                    .iter()
                    .find(|c| c.unlocks_formation == Some(MilitaryFormation::Corps))
                    .unwrap()
                    .kind;
                w.grant_civic(C, unlock);
            }
            (
                spawn(w, C, UnitKind::Warrior, 10),
                spawn(w, C, UnitKind::Warrior, 11),
            )
        });
        let mut ai = NpcDriver::new();
        let decision = tactical_decision(&mut sim, &mut ai);
        let cmd = decision.command().clone();
        if merge {
            assert_eq!(
                cmd,
                Command::Unit(UnitOrder::MergeUnits {
                    primary: guard,
                    reinforcement: reserve
                })
            );
        } else {
            assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}) if unit==guard),
                "{cmd:?}"
            );
        }
        sim.execute_decision(C, decision).unwrap();
        assert_eq!(
            sim.state().units().get(guard).unwrap().plot == plot(10),
            merge
        );
    }
}

#[test]
fn independent_cities_mobilize_separate_rosters_against_their_own_attackers() {
    let (mut sim, armies) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 1);
        found(w, B, 22);
        w.set_active_player(C);
        [(7, A), (15, B)].map(|(x, attacker)| {
            let city = found(w, C, x);
            let roster = vec![
                spawn(w, C, UnitKind::Warrior, x - 1),
                spawn(w, C, UnitKind::Warrior, x + 1),
            ];
            let f = c6_sim::state::entities::FreeCity {
                roster: roster.clone(),
                ..Default::default()
            };
            w.set_city_identity_independent(city, Some(Box::new(f)));
            w.record_aggressor(plot(x), attacker);
            (city, roster, attacker)
        })
    });
    let mut ai = NpcDriver::new();
    for (city, units, attacker) in armies {
        let cmd = tactical(&mut sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity { city, units })
        );
        sim.execute(C, cmd).unwrap();
        let raid = sim
            .state()
            .cities()
            .get(city)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap()
            .retaliation
            .as_ref()
            .unwrap();
        assert_eq!(raid.attacker, attacker);
        ai = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
    }
}

#[test]
fn homeland_plans_one_refuge_per_plot_before_moving_the_stack() {
    let (mut sim, (builder, engineer, trader)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        let city = found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        for p in w
            .state()
            .board()
            .geometry()
            .neighborhood(plot(9), 2)
            .collect::<Vec<_>>()
        {
            w.claim_plot_for_city(city, p);
        }
        // Keep both civilians available for Homeland. Any job would
        // recruit its builder at priority two, before the safety pass.
        for p in w
            .state()
            .board()
            .geometry()
            .city_plots(plot(10))
            .collect::<Vec<_>>()
        {
            if p != plot(10) && w.state().board().city_owner(p) == Some(city) {
                w.set_improvement(p, c6_core::ImprovementKind::Farm);
            }
        }
        spawn(w, A, UnitKind::Warrior, 8);
        (
            spawn(w, C, UnitKind::Builder, 9),
            spawn(w, C, UnitKind::MilitaryEngineer, 9),
            spawn(w, C, UnitKind::Trader, 9),
        )
    });
    let mut ai = NpcDriver::new();
    let first = tactical(&mut sim, &mut ai);
    assert_eq!(
        first,
        Command::Movement(MovementOrder::MoveTo {
            unit: builder,
            destination: plot(10)
        })
    );
    sim.execute(C, first).unwrap();
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let second = npc_order(&sim, &mut ai);
    assert_eq!(second, npc_order(&sim, &mut restored));
    assert!(
        matches!(second,Command::Movement(MovementOrder::MoveTo{unit,..}) if unit==engineer),
        "{second:?}"
    );
    sim.execute(C, second).unwrap();
    let stop = sim.state().units().get(engineer).unwrap().plot;
    assert_ne!(stop, plot(9));
    assert_ne!(stop, plot(10));
    assert_eq!(sim.state().units().get(trader).unwrap().plot, plot(9));
    assert_eq!(npc_order(&sim, &mut ai), Command::EndTurn);
}

#[test]
fn homeland_scout_uses_quarter_damage_and_strict_strength_plus_fifteen() {
    for (hp, formation, flee) in [
        (75, MilitaryFormation::Single, true),
        (76, MilitaryFormation::Single, false),
        (100, MilitaryFormation::Single, false),
        (100, MilitaryFormation::Corps, true),
    ] {
        let (mut sim, scout) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 2);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(A, C, true);
            let archer = spawn(w, A, UnitKind::Archer, 16);
            w.set_unit_formation(archer, formation);
            let scout = spawn(w, C, UnitKind::Scout, 14);
            w.set_unit_hp(scout, hp);
            w.set_unit_xp(scout, 15);
            scout
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(
            view.spatial_queries(Default::default())
                .observed_influence()[plot(14).index()],
            if formation == MilitaryFormation::Corps {
                35
            } else {
                25
            }
        );
        let cmd = tactical(&mut sim, &mut NpcDriver::new());
        if flee {
            assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveTo{unit,..}) if unit==scout),
                "{hp} {cmd:?}"
            );
        } else {
            assert!(
                matches!(cmd,Command::Unit(UnitOrder::PromoteUnit{unit,..}) if unit==scout),
                "{hp} {cmd:?}"
            );
        }
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn ranged_garrison_approaches_then_swaps_once_across_checkpoint() {
    let (mut sim, (guard, archer)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        spawn(w, A, UnitKind::Catapult, 8);
        (
            spawn(w, C, UnitKind::Warrior, 10),
            spawn(w, C, UnitKind::Archer, 12),
        )
    });
    let mut ai = NpcDriver::new();
    let approach = tactical(&mut sim, &mut ai);
    assert_eq!(
        approach,
        Command::Movement(MovementOrder::MoveTo {
            unit: archer,
            destination: plot(11)
        })
    );
    sim.execute(C, approach).unwrap();
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    let order = npc_order(&sim, &mut restored);
    assert_eq!(order, npc_order(&sim, &mut ai));
    assert_eq!(
        order,
        Command::Movement(MovementOrder::SwapUnits {
            avoid_danger: false,
            unit: archer,
            to: sim.state().units().get(guard).unwrap().plot
        })
    );
    sim.execute(C, order).unwrap();
    assert_eq!(tactical(&mut sim, &mut ai), Command::EndTurn);
}

#[test]
fn first_melee_guard_is_not_replaced_by_a_later_stronger_candidate() {
    let (mut sim, guard) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        spawn(w, A, UnitKind::Catapult, 8);
        let guard = spawn(w, C, UnitKind::Warrior, 11);
        spawn(w, C, UnitKind::Swordsman, 9);
        guard
    });
    let order = tactical(&mut sim, &mut NpcDriver::new());
    assert_eq!(
        order,
        Command::Movement(MovementOrder::MoveUnit {
            unit: guard,
            to: plot(10)
        })
    );
    sim.execute(C, order).unwrap();
}

#[test]
fn naval_patrol_recruits_a_damaged_galley_inside_and_outside_territory() {
    for own in [false, true] {
        let (mut sim, ship) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 21);
            for x in 11..15 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            let city = found(w, C, 10);
            w.set_active_player(C);
            if own {
                w.claim_plot_for_city(city, plot(13));
            }
            let ship = spawn(w, C, UnitKind::Galley, 13);
            w.set_unit_hp(ship, 79);
            ship
        });
        // NavalPatrolNode issues MoveTo with flags zero for exploration.
        let order = tactical(&mut sim, &mut NpcDriver::new());
        assert_eq!(
            order,
            Command::Movement(MovementOrder::MoveTo {
                unit: ship,
                destination: plot(14)
            })
        );
        sim.execute(C, order).unwrap();
        assert_eq!(sim.state().units().get(ship).unwrap().plot, plot(14));
    }
}

#[test]
fn wander_draws_uniformly_in_planner_order_even_with_one_stop() {
    for single in [true, false] {
        let (mut sim, reserve) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 21);
            if single {
                for p in w
                    .state()
                    .board()
                    .geometry()
                    .neighborhood(plot(11), 2)
                    .collect::<Vec<_>>()
                {
                    if ![plot(10), plot(11), plot(12)].contains(&p) {
                        w.set_terrain(p, Terrain::Mountain, false);
                    }
                }
            }
            found(w, C, 10);
            w.set_active_player(C);
            let occupied = spawn(w, C, UnitKind::Warrior, 10);
            w.set_unit_movement(occupied, MovementPoints::ZERO);
            spawn(w, C, UnitKind::Trader, 12);
            spawn(w, C, UnitKind::Warrior, 11)
        });
        let mut driver = NpcDriver::new();
        let mut moved = false;
        for _ in 0..16 {
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            let mut expected = sim.state().rng().gameplay;
            let decision = driver.decide_from_view(&v);
            let cmd = decision.command().clone();
            if let Command::Movement(
                MovementOrder::MoveUnit { unit, to }
                | MovementOrder::MoveVia {
                    unit,
                    destination: to,
                    ..
                },
            ) = cmd
                && unit == reserve
            {
                let mut q = v.spatial_queries(Default::default());
                let options = q
                    .planning_reach(reserve)
                    .iter()
                    .filter(|a| a.turn == 0 && a.plot != plot(10) && a.plot != plot(11))
                    .map(|a| a.plot)
                    .collect::<Vec<_>>();
                assert_eq!(options.len() == 1, single);
                let index = expected.draw_index(options.len());
                assert!(decision.has_draws());
                let destination = options[index];
                // Wander queues the selected destination in one operation.
                // Verify every waypoint, including the first legal stop.
                assert_eq!(to, destination);
                let path = q.ordered(reserve, destination, MovePolicy::MOVE).unwrap();
                let via = match &cmd {
                    Command::Movement(MovementOrder::MoveVia { via, .. }) => via.as_slice(),
                    _ => &[],
                };
                assert!(
                    via.iter()
                        .copied()
                        .chain([to])
                        .eq(path.iter().map(|a| a.plot))
                );
                moved = true;
            }
            assert_ne!(cmd, Command::EndTurn);
            sim.execute_decision(C, decision).unwrap();
            if moved {
                assert_eq!(sim.state().rng().gameplay, expected);
                break;
            }
        }
        assert!(moved);
    }
}

#[test]
fn wounded_defender_keeps_alert_without_fortify_or_skip_reissue() {
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        let id = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_hp(id, 90);
        id
    });
    sim.execute(C, Command::Movement(MovementOrder::Alert { unit }))
        .unwrap();
    assert_eq!(tactical(&mut sim, &mut NpcDriver::new()), Command::EndTurn);
}

#[test]
fn queued_repair_finishes_the_worker_activation_without_a_skip_order() {
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        let id = spawn(w, C, UnitKind::Builder, 10);
        w.set_unit_hp(id, 50);
        id
    });
    sim.execute(C, Command::Movement(MovementOrder::RestRepair { unit }))
        .unwrap();
    let cmd = tactical(&mut sim, &mut NpcDriver::new());
    assert_eq!(cmd, Command::EndTurn);
    sim.execute(C, cmd).unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(
        (u.hp, u.orders),
        (
            70,
            UnitOrders::active(c6_sim::state::UnitOperation::RestRepair)
        )
    );
}

#[test]
fn naval_camp_patrol_bids_on_the_first_unknown_coast_only() {
    use c6_rules::barbarians::{TribeKind, TribeName};
    for coast in [true, false] {
        let (mut sim, ship) = scenario(super::BARBS, |w| {
            found(w, A, 1);
            found(w, B, 21);
            w.place_camp(plot(8), 1);
            let tribe = w
                .start_tribe(
                    plot(8),
                    TribeName {
                        kind: TribeKind::Naval,
                        number: 1,
                    },
                )
                .unwrap();
            for x in 10..=13 {
                if x != 13 || coast {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                }
            }
            let ship = spawn(w, C, UnitKind::Galley, 10);
            w.set_unit_tribe(ship, Some(tribe));
            w.set_active_player(C);
            ship
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.is_discovered(plot(12)) && !v.is_discovered(plot(13)));
        let mut q = v.spatial_queries(Default::default());
        assert!(q.planning_reach(ship).iter().all(|a| a.plot != plot(13)));
        let mut expected = vec![plot(11), plot(12)];
        if coast {
            expected.push(plot(13));
        }
        assert_eq!(q.naval_camp_patrol(ship).unwrap(), expected);
        assert!(q.planning_reach(ship).iter().all(|a| a.plot != plot(13)));
        let mut rng = sim.state().rng().gameplay;
        let index = rng.draw_index(expected.len());
        let decision = tactical_decision(&mut sim, &mut NpcDriver::new());
        assert!(decision.has_draws());
        sim.execute_decision(C, decision).unwrap();
        assert_eq!(sim.state().units().get(ship).unwrap().plot, expected[index]);
    }
}
