use super::*;
use c6_sim::state::{Expedition, ExpeditionProgress};

fn mission(w: &mut WorldMut<'_>, assault: bool, members: &[UnitId]) -> TribeId {
    w.set_active_player(C);
    let city = found(w, A, 2);
    found(w, B, 22);
    let (tribe, scout) = camp(w, 14, 15);
    w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
    for &id in members {
        w.edit_unit(id, |u| u.tribe = Some(tribe));
    }
    w.edit_tribe(tribe, |t| {
        t.expedition = Some(Expedition {
            target: ScoutReport {
                city,
                owner: A,
                plot: plot(2),
                difficulty: Difficulty::Prince,
            },
            members: members.to_vec(),
            assault,
            progress: if assault {
                ExpeditionProgress::Assembled
            } else {
                ExpeditionProgress::Recruited
            },
        })
    });
    tribe
}

fn restore(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

#[test]
fn nearby_builder_outscores_a_camp_threat_even_when_the_assault_designates_another_enemy() {
    let ids = stock_rules().1;
    for assault in [false, true] {
        for kind in [ids.warrior, ids.archer] {
            let (mut sim, (u, builder)) = scenario(PLAYERS, |w| {
                let u = spawn(w, C, kind, 11);
                mission(w, assault, &[u]);
                spawn(w, A, ids.warrior, 12);
                (u, spawn(w, B, ids.builder, 10))
            });
            let mut ai = NpcDriver::new();
            let cmd = choose(&sim, &mut ai);
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::MoveUnit {
                    unit: u,
                    to: plot(10)
                })
            );
            sim.execute(C, cmd).unwrap();
            assert!(sim.state().units().get(builder).is_none());
            assert_eq!(sim.state().barbarian_captures()[0].captor, u);
            assert!(sim.state().tribes()[0].expedition.is_none());
            assert_eq!(
                sim.state().tribes()[0].last_recruit,
                Some(sim.state().turn())
            );
            let mut copy = restore(&ai);
            let next = choose(&sim, &mut ai);
            assert_eq!(next, choose(&resume(sim.snapshot()), &mut copy));
            assert_eq!(ai.state(), copy.state());
            sim.validate(C, &next).unwrap();
        }
    }
}

#[test]
fn entry_rechecks_civilian_identity_and_camp_after_checkpoint() {
    let ids = stock_rules().1;
    let (mut sim, (unit, builder)) = scenario(PLAYERS, |w| {
        let unit = spawn(w, C, ids.archer, 11);
        mission(w, true, &[unit]);
        (unit, spawn(w, B, ids.builder, 9))
    });
    let mut ai = NpcDriver::new();
    let first = choose(&sim, &mut ai);
    assert_eq!(
        first,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) })
    );
    sim.execute(C, first).unwrap();
    let entry = Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) });
    for variant in 0..3 {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        if variant == 1 {
            w.remove_unit(builder);
        }
        if variant == 2 {
            assert!(w.remove_camp(stock_rules().0, plot(14)));
        }
        let mut copy = resume(s);
        let cmd = choose(&copy, &mut restore(&ai));
        if variant == 0 {
            assert_eq!(cmd, entry)
        } else if variant == 1 {
            assert_ne!(cmd, entry)
        }
        copy.execute(C, cmd).unwrap();
        if variant == 0 {
            assert_eq!(copy.state().barbarian_captures()[0].captor, unit);
        }
    }
}

#[test]
fn scout_returns_along_known_corridor_with_a_future_blocker() {
    let ids = stock_rules().1;
    let (mut sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 20);
        found(w, B, 16);
        for i in 0..192 {
            if i / 24 != 3 {
                w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
            }
        }
        let (tribe, scout) = camp(w, 3, 13);
        let watcher = spawn(w, C, ids.warrior, 6);
        w.edit_unit(watcher, |u| u.movement = MovementPoints::ZERO);
        spawn(w, A, ids.warrior, 7);
        w.edit_tribe(tribe, |t| {
            t.report = Some(ScoutReport {
                city,
                owner: A,
                plot: plot(20),
                difficulty: Difficulty::Prince,
            })
        });
        for x in 3..=13 {
            let m = c6_sim::visibility::snapshot_plot_for_player(
                stock_rules().0,
                w.state(),
                C,
                plot(x),
            );
            w.remember_plot(C, plot(x), m);
        }
        scout
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(12)
        })
    );
    sim.execute(C, cmd).unwrap();
    let mut copy = restore(&ai);
    let next = choose(&sim, &mut ai);
    assert_eq!(next, choose(&resume(sim.snapshot()), &mut copy));
    assert_eq!(
        next,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(11)
        })
    );
    sim.execute(C, next).unwrap();
}

pub(super) fn assert_live_expedition(s: &GameState, id: TribeId) {
    let t = &s.tribes()[id.index()];
    let e = t.expedition.as_ref().expect("expedition in progress");
    assert!(!e.members.is_empty());
    // Dispersal ends the camp's activation, but does not tear
    // down its operation. A replacement camp has a distinct ID.
    let camp = s.camps().iter().find(|c| c.tribe == Some(id));
    assert_eq!(camp.map(|c| c.plot), t.alive.then_some(t.camp));
    if t.alive {
        assert!(s.board().has_camp(t.camp));
    } else {
        assert!(t.defender.is_none());
        assert_eq!(t.needed, [0; 4]);
        assert!(t.raid_target(s.turn()).is_none());
    }
    assert_eq!(s.cities().get(e.target.city).unwrap().owner, e.target.owner);
    for (slot, &uid) in e.members.iter().enumerate() {
        assert!(!e.members[..slot].contains(&uid));
        assert!(!s.barbarian_captures().iter().any(|c| c.captor == uid));
        assert_eq!(s.units().get(uid).unwrap().tribe, Some(id));
    }
}

#[test]
fn duel_midgame_raid_commands_preserve_live_membership_and_target_identity() {
    // Start at the reporting activation so major production choices cannot
    // remove the camps before the checkpoint. Neither raid is preassigned.
    let ids = stock_rules().1;
    let (sim, (land, target)) = scenario(PLAYERS, |w| {
        w.set_turn(60);
        w.set_active_player(C);
        let target = ScoutReport {
            city: found(w, A, 3),
            owner: A,
            plot: plot(3),
            difficulty: Difficulty::Prince,
        };
        found(w, B, 22);
        let (land, _) = camp(w, 10, 11);
        for (x, kind) in [(6, ids.warrior), (7, ids.warrior), (8, ids.archer)] {
            let unit = spawn(w, C, kind, x);
            w.edit_unit(unit, |u| u.tribe = Some(land));
        }
        w.edit_tribe(land, |t| {
            t.boldness = 24;
            t.report = Some(target);
        });
        // The galley can see its camp but cannot enter it to report.
        for x in 14..17 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.place_camp(plot(17), 1);
        let sea = w
            .start_tribe(
                plot(17),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 1,
                },
            )
            .unwrap();
        let scout = spawn(w, C, ids.galley, 14);
        let guard = spawn(w, C, ids.spearman, 17);
        for unit in [scout, guard] {
            w.edit_unit(unit, |u| u.tribe = Some(sea));
        }
        w.edit_tribe(sea, |t| {
            t.scout = scout;
            t.defender = guard;
            t.report = Some(target);
        });
        (land, target)
    });
    let mut runner = c6_ai::stock_heuristic_runner(sim);
    let mut abandoned = 0;
    let mut delivered = 0;
    let mut deployed = 0;
    let mut naval = 0;
    let mut arrivals = 0;
    let mut returns = 0;
    let mut checkpoint = None;
    let mut expected = Vec::new();
    for turn in 60..=120 {
        runner
            .run_until_observed(turn, |actor, kind, cmd, forced| {
                if checkpoint.is_some() {
                    expected.push((actor, cmd.clone(), forced));
                }
                if kind != PlayerKind::Barbarian {
                    return;
                }
                assert!(!forced, "turn {turn}");
                if let Command::Raid(order) = cmd {
                    match order {
                        RaidOrder::AbandonScoutReport { .. } => abandoned += 1,
                        RaidOrder::DeliverScoutReport { .. } => delivered += 1,
                        RaidOrder::AdvanceExpedition { .. } => arrivals += 1,
                        RaidOrder::ReturnRaid { .. } => returns += 1,
                        _ => (),
                    }
                }
            })
            .unwrap();
        let s = runner.sim.state();
        for (i, t) in s.tribes().iter().enumerate() {
            if t.expedition.is_none() {
                continue;
            }
            if turn == 60 && i == land.index() {
                let expedition = t.expedition.as_ref().unwrap();
                assert_eq!(expedition.target, target);
                assert_eq!(expedition.members.len(), 3);
                assert_eq!(t.last_delivery, Some(turn));
                assert_eq!(t.last_recruit, Some(turn));
                checkpoint = Some(bincode::serialize(&runner.snapshot()).unwrap());
            }
            assert_live_expedition(s, TribeId::new(i as u32));
            if t.last_recruit == Some(turn) {
                deployed += 1;
                if t.name.kind == TribeKind::Naval {
                    naval += 1;
                }
            }
        }
    }
    let mut replay = c6_ai::MatchRunner::from_snapshot(
        bincode::deserialize(&checkpoint.unwrap()).unwrap(),
        vec![
            Box::new(c6_ai::HeuristicPolicy::new()),
            Box::new(c6_ai::HeuristicPolicy::new()),
        ],
        false,
    );
    let mut orders = expected.iter();
    assert!(!expected.is_empty());
    replay
        .run_until_observed(120, |actor, _, command, forced| {
            assert_eq!(orders.next(), Some(&(actor, command.clone(), forced)));
        })
        .unwrap();
    assert_eq!(orders.next(), None);
    assert!(replay.snapshot() == runner.snapshot());
    assert!(
        abandoned > 0 && naval == 0 && returns <= arrivals,
        "{delivered} deliveries, {deployed} launches, {naval} naval, {arrivals} arrivals, {returns} returns"
    );
    assert!(delivered > 0 && deployed > 0 && arrivals > 0);
}

#[test]
fn spread_team_assigns_both_flanks_before_a_higher_field_tier_can_intervene() {
    let ids = stock_rules().1;
    let (mut sim, (first, second)) = scenario(PLAYERS, |w| {
        let left = spawn(w, C, ids.archer, 7);
        let right = spawn(w, C, ids.archer, 11);
        mission(w, false, &[left, right]);
        spawn(w, A, ids.warrior, 5);
        spawn(w, A, ids.warrior, 13);
        (left, right)
    });
    let mut ai = NpcDriver::new();
    let attack = |attacker, x| {
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Ranged,
            plot: plot(x),
        })
    };
    // The right flank threatens the home camp. Both targets belong
    // to one operation assignment, eight hexes apart.
    let cmd = choose(&sim, &mut ai);
    assert_eq!(cmd, attack(first, 5));
    sim.execute(C, cmd).unwrap();
    let mut copy = restore(&ai);
    let next = choose(&sim, &mut ai);
    assert_eq!(next, choose(&resume(sim.snapshot()), &mut copy));
    assert_eq!(next, attack(second, 13));
    sim.execute(C, next).unwrap();
}

#[test]
fn a_raid_does_not_reopen_the_same_attack_node_when_the_first_captor_vacates_the_pass() {
    let ids = stock_rules().1;
    let (mut sim, (first, second, victims)) = scenario(PLAYERS, |w| {
        let first = spawn(w, C, ids.warrior, 9);
        let second = spawn(w, C, ids.horseman, 8);
        mission(w, false, &[first, second]);
        for p in [34, 35, 58, 60, 83, 106, 108, 130, 131] {
            w.set_terrain(PlotId::new(p), Terrain::Mountain, false);
        }
        let victims = [59, 107].map(|p| spawn_at(w, A, ids.builder, PlotId::new(p)));
        (first, second, victims)
    });
    let mut ai = NpcDriver::new();
    let mut issued = Vec::new();
    for _ in 0..32 {
        let mut cold = restore(&ai);
        let cmd = choose(&sim, &mut ai);
        assert_eq!(cmd, choose(&resume(sim.snapshot()), &mut cold));
        if cmd == Command::EndTurn {
            break;
        }
        sim.execute(C, cmd.clone()).unwrap();
        issued.push(cmd);
    }
    assert_eq!(
        issued.first(),
        Some(&Command::Movement(MovementOrder::MoveUnit {
            unit: first,
            to: plot(10)
        })),
        "{issued:?}"
    );
    assert!(sim.state().units().get(second).is_some());
    assert_eq!(
        victims
            .into_iter()
            .filter(|&id| sim.state().units().get(id).is_none())
            .count(),
        1,
        "{issued:?}"
    );
}

#[test]
fn capture_preempts_arrival_and_return_even_when_the_only_member_is_already_in_position() {
    let ids = stock_rules().1;
    for returning in [false, true] {
        let x = if returning { 13 } else { 4 };
        let (mut sim, (tribe, unit, victim)) = scenario(PLAYERS, |w| {
            let unit = spawn(w, C, ids.warrior, x);
            let tribe = mission(w, false, &[unit]);
            if returning {
                w.edit_tribe(tribe, |t| {
                    t.expedition.as_mut().unwrap().progress = ExpeditionProgress::Returning;
                    t.raid_score = 10;
                });
            }
            (tribe, unit, spawn(w, B, ids.builder, x - 1))
        });
        let milestone = Command::Raid(if returning {
            RaidOrder::ReturnRaid { tribe }
        } else {
            RaidOrder::AdvanceExpedition { tribe }
        });
        sim.validate(C, &milestone).unwrap();
        let mut ai = NpcDriver::new();
        let cmd = choose(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit {
                unit,
                to: plot(x - 1)
            })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(victim).is_none());
        let t = &sim.state().tribes()[tribe.index()];
        assert!(t.expedition.is_none() && t.raided.is_empty());
        assert!(sim.validate(C, &milestone).is_err());
        let mut cold = restore(&ai);
        let next = choose(&sim, &mut ai);
        assert_eq!(next, choose(&resume(sim.snapshot()), &mut cold));
        assert_eq!(ai.state(), cold.state());
        sim.validate(C, &next).unwrap();
    }
}
