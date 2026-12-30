use super::*;

fn resume(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

#[test]
fn ordinary_tactics_occupy_exposed_layers_and_resume_only_at_the_named_target() {
    let ids = stock_rules().1;
    for kind in [ids.trader, ids.missionary] {
        let (mut sim, (unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let target = spawn(w, A, kind, 9);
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
            w.set_active_player(C);
            (spawn(w, C, ids.warrior, 10), target)
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
        );
        sim.execute(C, cmd).unwrap();
        let mut copy = sim.snapshot();
        copy.world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(target, plot(6));
        let moved = Simulator::from_snapshot(copy);
        assert!(!matches!(
            npc_order(&moved, &mut resume(&ai)),
            Command::Combat(
                CombatOrder::PlunderTradeRoute { .. } | CombatOrder::CondemnHeretic { .. }
            )
        ));
        let cmd = npc_order(&sim, &mut resume(&ai));
        assert_eq!(cmd, npc_order(&sim, &mut ai));
        assert_eq!(
            cmd,
            Command::Combat(if kind == ids.trader {
                CombatOrder::PlunderTradeRoute { unit }
            } else {
                CombatOrder::CondemnHeretic { unit }
            })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(target).is_none());
        assert!(sim.state().trade_routes().is_empty());
    }
}

#[test]
fn plunder_follows_civilian_capture_and_requires_an_active_route() {
    let ids = stock_rules().1;
    for active in [false, true] {
        let (mut sim, (unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let trader = spawn(w, A, ids.trader, 9);
            if active {
                w.add_trade_route(c6_sim::state::TradeRoute {
                    owner: A,
                    origin: home,
                    destination: away,
                    trader_unit: trader,
                    path: Vec::new(),
                    started_turn: 1,
                    turns_remaining: 5,
                });
            }
            w.set_active_player(C);
            let target = spawn(w, A, ids.builder, 11);
            (spawn(w, C, ids.warrior, 10), target)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let trader = v
            .iter_visible_foreign_units()
            .find(|u| u.kind == ids.trader)
            .unwrap();
        assert_eq!(v.visible_occupation_target(trader.id).is_some(), active);
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(target).is_none());
    }
}

#[test]
fn dual_weapon_unit_prefers_legal_close_combat_then_uses_range_at_distance() {
    let (r, ids) = stock_rules();
    let immortal = r
        .units
        .iter()
        .find(|u| u.key == "persian_immortal")
        .unwrap()
        .kind;
    for (x, mode) in [(9, AttackMode::Melee), (8, AttackMode::Ranged)] {
        let (mut sim, unit) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.place_camp(plot(10), 1);
            spawn(w, A, ids.warrior, x);
            w.set_active_player(C);
            spawn(w, C, immortal, 10)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.can_attack(unit, AttackMode::Ranged, plot(x)));
        assert_eq!(v.can_attack(unit, AttackMode::Melee, plot(x)), x == 9);
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Combat(CombatOrder::Attack {
                attacker: unit,
                mode,
                plot: plot(x)
            })
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn return_forecast_uses_proposed_hill_then_matches_live_move_and_preserves_fog() {
    let ids = stock_rules().1;
    let (mut sim, (unit, opponent)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let opponent = spawn(w, A, ids.warrior, 8);
        w.set_terrain(plot(9), Terrain::Grassland, true);
        // The hill blocks sight from the firing unit. Observe the opponent independently.
        spawn(w, C, ids.builder, 7);
        w.set_active_player(C);
        (spawn(w, C, ids.warrior, 10), opponent)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let plain = v.forecast_return(unit, opponent).unwrap();
    let hill = v.forecast_return_at(unit, opponent, plot(9)).unwrap();
    assert_eq!(hill.defender_strength, plain.defender_strength + 3);
    assert!(hill.defender_damage < plain.defender_damage);
    assert!(v.forecast_return_at(unit, opponent, plot(18)).is_none());
    let mut unseen = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = unseen.world_mut(&mut context);
    w.update_player_sight(C, |p, _, _| {
        p.visible.remove(plot(9).index());
    });
    w.set_feature(plot(9), c6_rules::Feature::Woods);
    let fog = Simulator::from_snapshot(unseen);
    let vf = PlayerView::from_simulator(&fog, C).unwrap();
    assert!(!vf.is_visible(plot(9)));
    assert_eq!(vf.forecast_return_at(unit, opponent, plot(9)), Some(hill));
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) }),
    )
    .unwrap();
    let after = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(after.forecast_return(unit, opponent), Some(hill));
}

#[test]
fn district_reply_uses_the_projected_battery_position() {
    let ids = stock_rules().1;
    let (sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 8);
        found(w, B, 21);
        w.edit_city(city, |c| {
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        w.player_mut(A).unwrap().set_highest_ranged_strength(35);
        w.set_terrain(plot(9), Terrain::Grassland, true);
        // The hill blocks sight from the firing unit. Observe the opponent independently.
        spawn(w, C, ids.builder, 7);
        w.set_active_player(C);
        spawn(w, C, ids.catapult, 10)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let plain = v.projected_site_return(unit, plot(8)).unwrap();
    let hill = v.projected_site_return_at(unit, plot(8), plot(9)).unwrap();
    assert_eq!(hill.defender_strength, plain.defender_strength + 3);
    assert!(hill.defender_damage < plain.defender_damage);
    assert!(
        v.projected_site_return_at(unit, plot(8), plot(18))
            .is_none()
    );
}

#[test]
fn friendly_or_neutral_trader_suppresses_the_religious_target_on_its_tile() {
    let ids = stock_rules().1;
    for owner in [None, Some(B), Some(C)] {
        let (mut sim, unit) = scenario(MINOR, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            found(w, C, 13);
            spawn(w, C, ids.archer, 13);
            w.set_war(C, A, true);
            let faith = crate::layers::religion(w, A, home);
            let target = spawn(w, A, ids.missionary, 9);
            w.edit_unit(target, |u| u.religion = Some(faith));
            if let Some(player) = owner {
                spawn(w, player, ids.trader, 9);
            }
            w.set_active_player(C);
            spawn(w, C, ids.warrior, 9)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.can_condemn_heretic(unit));
        let cmd = ready(&mut sim, &mut NpcDriver::new());
        assert_eq!(
            cmd == Command::Combat(CombatOrder::CondemnHeretic { unit }),
            owner.is_none(),
            "{cmd:?}"
        );
    }
}

#[test]
fn religious_group_stages_ranged_partner_then_releases_the_supported_guard() {
    use c6_rules::barbarians::{TribeKind, TribeName};
    let ids = stock_rules().1;
    for partner in [false, true] {
        let (mut sim, (guard, field)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            let faith = crate::layers::religion(w, A, home);
            w.place_camp(plot(11), 1);
            let tribe = w
                .start_tribe(
                    plot(11),
                    TribeName {
                        kind: TribeKind::Melee,
                        number: 1,
                    },
                )
                .unwrap();
            // The camp is occupied, so its designated guard cannot return
            // during Defend Camps. It remains eligible for this later pass.
            let blocker = spawn(w, C, ids.warrior, 11);
            w.edit_unit(blocker, |u| u.movement = MovementPoints::ZERO);
            let guard = spawn(w, C, ids.warrior, 10);
            w.edit_unit(guard, |u| u.tribe = Some(tribe));
            w.edit_tribe(tribe, |t| t.defender = guard);
            for x in [9, 13] {
                let missionary = spawn(w, A, ids.missionary, x);
                w.edit_unit(missionary, |u| u.religion = Some(faith));
            }
            let field = partner.then(|| spawn(w, C, ids.archer, 12));
            w.set_active_player(C);
            (guard, field)
        });
        let mut ai = NpcDriver::new();
        let Some(field) = field else {
            assert_ne!(
                *ai.decide(&sim).command(),
                Command::Movement(MovementOrder::MoveUnit {
                    unit: guard,
                    to: plot(9)
                })
            );
            continue;
        };
        // The planner includes the route through the occupied camp. The
        // archer can reach the first missionary on turn two with moves
        // left. Once assigned, the covered target is worth 100 + 150/2,
        // more than the adjacent missionary's 150. Execution routes around
        // the stationary blocker before the guard condemns the target.
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(
            v.spatial_queries()
                .planning_reach(field)
                .iter()
                .any(|a| a.plot == plot(9) && a.turn == 1 && !a.remaining.is_zero())
        );
        for expected in [
            Command::Movement(MovementOrder::MoveVia {
                unit: field,
                via: vec![PlotId::new(108)],
                destination: PlotId::new(107),
            }),
            Command::Movement(MovementOrder::MoveUnit {
                unit: guard,
                to: plot(9),
            }),
            Command::Combat(CombatOrder::CondemnHeretic { unit: guard }),
        ] {
            let mut restored = resume(&ai);
            let copy = Simulator::from_snapshot(sim.snapshot());
            let cmd = npc_order(&sim, &mut ai);
            assert_eq!(cmd, expected);
            assert_eq!(npc_order(&copy, &mut restored), cmd);
            assert_eq!(restored.state(), ai.state());
            sim.execute(C, cmd).unwrap();
        }
    }
}

#[test]
fn religious_parent_requires_a_live_swap_or_an_alternative_approach() {
    let ids = stock_rules().1;
    for movable in [true, false] {
        let (mut sim, (unit, friend, target)) = scenario(BARBS, |w| {
            let city = found(w, A, 2);
            found(w, B, 21);
            let faith = crate::layers::religion(w, A, city);
            let target = spawn(w, A, ids.missionary, 8);
            w.edit_unit(target, |u| u.religion = Some(faith));
            w.set_active_player(C);
            let unit = spawn(w, C, ids.horseman, 10);
            let friend = spawn(w, C, ids.archer, 9);
            w.edit_unit(friend, |u| {
                u.has_moved = true;
                if !movable {
                    u.movement = c6_core::MovementPoints::ZERO;
                }
            });
            (unit, friend, target)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut q = v.spatial_queries();
        assert!(q.occupation_positions(target, plot(8)).is_empty());
        assert!(q.occupation_positions(unit, plot(18)).is_empty());
        let positions = q.occupation_positions(unit, plot(8));
        assert_eq!(
            positions
                .iter()
                .any(|p| p.plot == plot(9) && p.occupant == Some(friend)),
            movable
        );
        assert!(positions.iter().any(|p| !p.next_turn && p.plot != plot(9)));
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        if movable {
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::SwapUnits {
                    first: unit,
                    second: friend
                })
            );
        } else {
            let Command::Movement(MovementOrder::MoveVia {
                destination,
                unit: id,
                ..
            }) = cmd
            else {
                panic!("{cmd:?}")
            };
            assert_eq!(id, unit);
            assert_ne!(destination, plot(9));
            assert_eq!(v.distance(destination, plot(8)), 1);
        }
        sim.execute(C, cmd).unwrap();
        let mut moved = sim.snapshot();
        moved
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(target, plot(6));
        let advance = Command::Movement(MovementOrder::MoveUnit { unit, to: plot(8) });
        assert_ne!(
            npc_order(&Simulator::from_snapshot(moved), &mut resume(&ai)),
            advance
        );
        for expected in [
            advance,
            Command::Combat(CombatOrder::CondemnHeretic { unit }),
        ] {
            let mut restored = resume(&ai);
            let copy = Simulator::from_snapshot(sim.snapshot());
            assert_eq!(npc_order(&copy, &mut restored), expected);
            let cmd = npc_order(&sim, &mut ai);
            assert_eq!(cmd, expected);
            assert_eq!(restored.state(), ai.state());
            sim.execute(C, cmd).unwrap();
        }
    }
}

#[test]
fn low_clusters_take_the_first_plot_but_never_mix_religion_and_support() {
    let ids = stock_rules().1;
    for religious_first in [true, false] {
        let (mut sim, (unit, ram, missionary)) = scenario(BARBS, |w| {
            let city = found(w, A, 2);
            found(w, B, 21);
            let faith = crate::layers::religion(w, A, city);
            let missionary = spawn(w, A, ids.missionary, if religious_first { 9 } else { 11 });
            w.edit_unit(missionary, |u| u.religion = Some(faith));
            let ram = spawn(
                w,
                A,
                ids.battering_ram,
                if religious_first { 11 } else { 9 },
            );
            w.set_active_player(C);
            (spawn(w, C, ids.warrior, 10), ram, missionary)
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
        );
        sim.execute(C, cmd).unwrap();
        assert_eq!(sim.state().units().get(ram).is_some(), religious_first);
        if religious_first {
            let cmd = npc_order(&sim, &mut resume(&ai));
            assert_eq!(cmd, Command::Combat(CombatOrder::CondemnHeretic { unit }));
            sim.execute(C, cmd).unwrap();
            assert!(sim.state().units().get(missionary).is_none());
        }
    }
}

#[test]
fn a_lone_support_unit_threatening_a_camp_preempts_civilian_entry() {
    let ids = stock_rules().1;
    let (mut sim, (unit, ram, worker)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(12), 1);
        let ram = spawn(w, A, ids.battering_ram, 11);
        let worker = spawn(w, A, ids.builder, 9);
        w.set_active_player(C);
        (spawn(w, C, ids.warrior, 10), ram, worker)
    });
    let cmd = npc_order(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) })
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().units().get(ram).is_none());
    assert!(sim.state().units().get(worker).is_some());
}

#[test]
fn secondary_support_cannot_recruit_a_source_outside_the_first_enemys_reach() {
    let ids = stock_rules().1;
    let (mut sim, (unit, other, ram)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        spawn(w, A, ids.warrior, 7);
        let ram = spawn(w, A, ids.battering_ram, 12);
        w.set_active_player(C);
        (
            spawn(w, C, ids.horseman, 6),
            spawn(w, C, ids.warrior, 14),
            ram,
        )
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Melee,
            plot: plot(7)
        })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: other,
            to: plot(13)
        })
    );
    sim.execute(C, cmd).unwrap();
    let mut gone = sim.snapshot();
    gone.world_mut(&mut c6_sim::SimRuntime::setup())
        .move_unit(ram, plot(19));
    let finish = Command::Movement(MovementOrder::MoveUnit {
        unit: other,
        to: plot(12),
    });
    assert_ne!(
        npc_order(&Simulator::from_snapshot(gone), &mut resume(&ai)),
        finish
    );
    assert_eq!(npc_order(&sim, &mut resume(&ai)), finish);
    sim.execute(C, finish).unwrap();
    assert!(sim.state().units().get(ram).is_none());
}

#[test]
fn support_uses_ordinary_assignment_and_rejects_stacked_primary_targets() {
    let ids = stock_rules().1;
    for second in [false, true] {
        let (mut sim, (unit, first)) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            // Spawn order opposes plot order. Equal one-turn profits use
            // the first plot unless more than one primary unit occupies it.
            spawn(w, A, ids.battering_ram, 11);
            let first = spawn(w, A, ids.battering_ram, 9);
            if second {
                spawn(w, A, ids.builder, 9);
            }
            w.set_active_player(C);
            (spawn(w, C, ids.warrior, 10), first)
        });
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit {
                unit,
                to: plot(if second { 11 } else { 9 })
            })
        );
        sim.execute(C, cmd).unwrap();
        assert_eq!(sim.state().units().get(first).is_some(), second);
    }
}

#[test]
fn neutral_primary_occupant_suppresses_religious_action_without_becoming_a_target() {
    let ids = stock_rules().1;
    for neutral in [false, true] {
        let (mut sim, unit) = scenario(MINOR, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            found(w, C, 13);
            spawn(w, C, ids.archer, 13);
            w.set_war(C, A, true);
            let faith = crate::layers::religion(w, A, home);
            let target = spawn(w, A, ids.missionary, 9);
            w.edit_unit(target, |u| u.religion = Some(faith));
            if neutral {
                spawn(w, B, ids.builder, 9);
            }
            w.set_active_player(C);
            spawn(w, C, ids.warrior, 9)
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(view.can_condemn_heretic(unit));
        let cmd = ready(&mut sim, &mut NpcDriver::new());
        assert_eq!(
            cmd == Command::Combat(CombatOrder::CondemnHeretic { unit }),
            !neutral,
            "{cmd:?}"
        );
    }
}

#[test]
fn flanking_responders_keep_roster_order_and_live_target_identity() {
    let ids = stock_rules().1;
    for kind in [ids.missionary, ids.trader] {
        let (mut sim, (first, second, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let target = spawn(w, A, kind, 10);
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
            // A melee pair can reserve distinct parents for condemnation.
            // Ranged responders contend for the target itself.
            let responder = if kind == ids.trader {
                ids.warrior
            } else {
                ids.archer
            };
            w.set_active_player(C);
            (
                spawn(w, C, responder, 11),
                spawn(w, C, responder, 9),
                target,
            )
        });
        let mut ai = NpcDriver::new();
        // Both units can stop on the same tile. Recruitment and planning
        // must agree even when roster and plot order run in reverse.
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut q = v.spatial_queries();
        for unit in [first, second] {
            q.reach(unit, if kind == ids.trader { 1 } else { 2 });
            assert!(q.arrival(plot(10)).is_some());
        }
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit {
                unit: first,
                to: plot(10)
            })
        );
        sim.execute(C, cmd).unwrap();
        let expected = Command::Combat(if kind == ids.trader {
            CombatOrder::PlunderTradeRoute { unit: first }
        } else {
            CombatOrder::CondemnHeretic { unit: first }
        });
        let mut stale = sim.snapshot();
        stale
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(target, plot(5));
        assert_ne!(
            npc_order(&Simulator::from_snapshot(stale), &mut resume(&ai)),
            expected
        );
        assert_eq!(npc_order(&sim, &mut resume(&ai)), expected);
        sim.execute(C, expected).unwrap();
    }
}

#[test]
fn occupation_and_support_bids_belong_to_the_original_pair_across_capture_and_restore() {
    let ids = stock_rules().1;
    for kind in [ids.missionary, ids.battering_ram] {
        let (mut sim, (captor, unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            spawn(w, A, ids.builder, 6);
            let captor = spawn(w, C, ids.warrior, 7);
            let unit = spawn(w, C, ids.warrior, 14);
            let target = spawn(w, A, kind, 13);
            if kind == ids.missionary {
                let faith = crate::layers::religion(w, A, home);
                w.edit_unit(target, |u| u.religion = Some(faith));
            }
            w.set_active_player(C);
            (captor, unit, target)
        });
        let mut ai = NpcDriver::new();
        let first = npc_order(&sim, &mut ai);
        assert_eq!(
            first,
            Command::Movement(MovementOrder::MoveUnit {
                unit: captor,
                to: plot(6)
            })
        );
        sim.execute(C, first).unwrap();
        let release = npc_order(&sim, &mut ai);
        assert!(matches!(
            release,
            Command::Raid(RaidOrder::EndEscort { .. })
        ));
        sim.execute(C, release).unwrap();
        for replace in [None, Some(unit), Some(target)] {
            let mut state = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            let mut actor = unit;
            if let Some(old) = replace {
                let u = w.remove_unit(old).unwrap();
                let new = spawn(&mut w, u.owner, u.kind, if old == unit { 14 } else { 13 });
                w.edit_unit(new, |n| n.religion = u.religion);
                if old == unit {
                    actor = new;
                }
            }
            let mut live = Simulator::from_snapshot(state).with_runtime_verification(true);
            let entry = Command::Movement(MovementOrder::MoveUnit {
                unit: actor,
                to: plot(13),
            });
            live.validate(C, &entry).unwrap();
            let mut cold = resume(&ai);
            let cmd = npc_order(&live, &mut cold);
            assert_eq!(
                cmd == entry,
                replace.is_none(),
                "{kind:?} {replace:?} {cmd:?}"
            );
            live.execute(C, cmd).unwrap();
        }
        assert_eq!(
            npc_order(&sim, &mut ai),
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(13) })
        );
    }
}
