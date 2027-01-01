use super::*;
use c6_core::UnitKind;
use c6_sim::state::ExpeditionProgress;

fn mission(w: &mut WorldMut<'_>, assault: bool, members: &[UnitId]) -> TribeId {
    w.set_active_player(C);
    let city = found(w, A, 2);
    found(w, B, 22);
    let (tribe, scout) = camp(w, 14, 15);
    w.set_unit_movement(scout, MovementPoints::ZERO);
    for &id in members {
        w.set_unit_tribe(id, Some(tribe));
    }
    w.launch_tribe_expedition(
        tribe,
        ScoutReport {
            city,
            owner: A,
            plot: plot(2),
            difficulty: Difficulty::Prince,
        },
        assault,
        members.to_vec(),
        if assault {
            ExpeditionProgress::Assembled
        } else {
            ExpeditionProgress::Recruited
        },
    );
    tribe
}

#[test]
fn an_unassigned_guard_taking_a_captive_does_not_end_an_empty_assault() {
    let (sim, tribe) = scenario(PLAYERS, |w| {
        let guard = spawn(w, C, UnitKind::Crossbowman, 11);
        let captive = spawn(w, C, UnitKind::Builder, 11);
        let tribe = mission(w, true, &[]);
        w.set_tribe_expedition_progress(tribe, ExpeditionProgress::Recruited);
        w.set_unit_tribe(guard, Some(tribe));
        w.record_barbarian_capture(captive, guard);
        tribe
    });
    let t = &sim.state().tribes()[tribe.index()];
    assert!(t.expedition.as_ref().unwrap().members.is_empty());
    assert!(t.last_recruit.is_none());
}

#[test]
fn raiders_enter_and_occupy_exposed_noncombat_layers() {
    use c6_sim::combat::occupation::Action;
    for (kind, action) in [
        (UnitKind::Trader, Action::Plunder),
        (UnitKind::Missionary, Action::Condemn),
    ] {
        let (mut sim, (unit, target)) = scenario(PLAYERS, |w| {
            let unit = spawn(w, C, UnitKind::Warrior, 11);
            mission(w, false, &[unit]);
            let home = w.state().players().get(A).unwrap().capital;
            let away = w.state().players().get(B).unwrap().capital;
            let target = spawn(w, A, kind, 10);
            if kind == UnitKind::Trader {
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
                let faith = crate::religion(w, A, home);
                w.set_unit_religion(target, Some(faith));
            }
            (unit, target)
        });
        let mut ai = NpcDriver::new();
        let order = choose(&sim, &mut ai);
        assert_eq!(
            order,
            Command::Movement(MovementOrder::AttackMove {
                unit,
                destination: plot(10)
            })
        );
        sim.execute(C, order).unwrap();
        let order = choose(&sim, &mut restore(&ai));
        assert_eq!(order, Command::Combat(CombatOrder::Occupy(unit, action)));
        sim.execute(C, order).unwrap();
        assert!(sim.state().units().get(target).is_none());
    }
}

fn restore(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

#[test]
fn nearby_builder_outscores_a_camp_threat_even_when_the_assault_designates_another_enemy() {
    for assault in [false, true] {
        for kind in [UnitKind::Warrior, UnitKind::Archer] {
            let (mut sim, (u, builder)) = scenario(PLAYERS, |w| {
                let u = spawn(w, C, kind, 11);
                mission(w, assault, &[u]);
                spawn(w, A, UnitKind::Warrior, 12);
                (u, spawn(w, B, UnitKind::Builder, 10))
            });
            let mut ai = NpcDriver::new();
            let cmd = choose(&sim, &mut ai);
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::AttackMove {
                    unit: u,
                    destination: plot(10)
                })
            );
            sim.execute(C, cmd).unwrap();
            assert!(sim.state().units().get(builder).is_none());
            assert_eq!(sim.state().barbarian_captures()[0].captor, u);
            let t = &sim.state().tribes()[0];
            assert_eq!(t.expedition.is_none(), assault);
            assert_eq!(t.last_recruit, assault.then_some(sim.state().turn()));
            let mut copy = restore(&ai);
            let next = choose(&sim, &mut ai);
            assert_eq!(next, choose(&resume(sim.snapshot()), &mut copy));
            assert_eq!(ai.state(), copy.state());
            sim.validate(C, &next).unwrap();
        }
    }
}

#[test]
fn assigned_entry_uses_the_plot_and_captures_only_present_civilians_after_checkpoint() {
    let (mut sim, (unit, builder)) = scenario(PLAYERS, |w| {
        let unit = spawn(w, C, UnitKind::Archer, 11);
        mission(w, true, &[unit]);
        (unit, spawn(w, B, UnitKind::Builder, 9))
    });
    let mut ai = NpcDriver::new();
    let first = choose(&sim, &mut ai);
    assert_eq!(
        first,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) })
    );
    sim.execute(C, first).unwrap();
    let entry = Command::Movement(MovementOrder::AttackMove {
        unit,
        destination: plot(9),
    });
    for variant in 0..3 {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        if variant == 1 {
            w.remove_unit(builder);
        }
        if variant == 2 {
            assert!(w.remove_camp(plot(14)));
        }
        let mut copy = resume(s);
        let cmd = choose(&copy, &mut restore(&ai));
        if variant != 2 {
            assert_eq!(cmd, entry);
        }
        copy.execute(C, cmd).unwrap();
        if variant == 0 {
            assert_eq!(copy.state().barbarian_captures()[0].captor, unit);
        } else if variant == 1 {
            assert_eq!(copy.state().units().get(unit).unwrap().plot, plot(9));
            assert!(copy.state().barbarian_captures().is_empty());
        }
    }
}

#[test]
fn scout_returns_along_known_corridor_with_a_future_blocker() {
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
        let watcher = spawn(w, C, UnitKind::Warrior, 6);
        w.set_unit_movement(watcher, MovementPoints::ZERO);
        spawn(w, A, UnitKind::Warrior, 7);
        w.set_tribe_report(
            tribe,
            Some(ScoutReport {
                city,
                owner: A,
                plot: plot(20),
                difficulty: Difficulty::Prince,
            }),
        );
        for x in 3..=13 {
            let m = c6_sim::visibility::snapshot_plot_for_player(w.state(), C, plot(x));
            w.remember_plot(C, plot(x), m);
        }
        scout
    });
    let mut ai = NpcDriver::new();
    let decode = choose(&sim, &mut ai);
    assert_eq!(decode, Command::Raid(RaidOrder::ReturnScout { scout }));
    sim.execute(C, decode).unwrap();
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
        for (x, kind) in [
            (6, UnitKind::Warrior),
            (7, UnitKind::Warrior),
            (8, UnitKind::Archer),
        ] {
            let unit = spawn(w, C, kind, x);
            w.set_unit_tribe(unit, Some(land));
        }
        w.set_tribe_boldness(land, 24);
        w.set_tribe_report(land, Some(target));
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
        let scout = spawn(w, C, UnitKind::Galley, 14);
        let guard = spawn(w, C, UnitKind::Spearman, 17);
        for unit in [scout, guard] {
            w.set_unit_tribe(unit, Some(sea));
        }
        w.set_tribe_scout(sea, scout);
        w.set_tribe_defender(sea, guard);
        w.set_tribe_report(sea, Some(target));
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
        crate::offline::drive(&mut runner, turn, |actor, kind, decision, forced| {
            let cmd = decision.command();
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
    );
    let mut orders = expected.iter();
    assert!(!expected.is_empty());
    crate::offline::drive(&mut replay, 120, |actor, _, decision, forced| {
        let command = decision.command();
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
    let (mut sim, (first, second)) = scenario(PLAYERS, |w| {
        let left = spawn(w, C, UnitKind::Archer, 7);
        let right = spawn(w, C, UnitKind::Archer, 11);
        mission(w, false, &[left, right]);
        spawn(w, A, UnitKind::Warrior, 5);
        spawn(w, A, UnitKind::Warrior, 13);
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
    let (mut sim, (first, second, victims)) = scenario(PLAYERS, |w| {
        let first = spawn(w, C, UnitKind::Warrior, 9);
        let second = spawn(w, C, UnitKind::Horseman, 8);
        mission(w, false, &[first, second]);
        for p in [34, 35, 58, 60, 83, 106, 108, 130, 131] {
            w.set_terrain(PlotId::new(p), Terrain::Mountain, false);
        }
        let victims = [59, 107].map(|p| spawn_at(w, A, UnitKind::Builder, PlotId::new(p)));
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
    for returning in [false, true] {
        let x = if returning { 13 } else { 4 };
        let (mut sim, (tribe, unit, victim)) = scenario(PLAYERS, |w| {
            let unit = spawn(w, C, UnitKind::Warrior, x);
            let tribe = mission(w, false, &[unit]);
            if returning {
                w.set_tribe_expedition_progress(tribe, ExpeditionProgress::Returning);
                w.set_tribe_raid_score(tribe, 10);
            }
            (tribe, unit, spawn(w, B, UnitKind::Builder, x - 1))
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
            Command::Movement(MovementOrder::AttackMove {
                unit,
                destination: plot(x - 1)
            })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(victim).is_none());
        let t = &sim.state().tribes()[tribe.index()];
        assert!(t.expedition.as_ref().unwrap().members.is_empty());
        assert!(t.raided.is_empty());
        assert!(sim.validate(C, &milestone).is_err());
        let mut cold = restore(&ai);
        let next = choose(&sim, &mut ai);
        assert_eq!(next, choose(&resume(sim.snapshot()), &mut cold));
        assert_eq!(ai.state(), cold.state());
        sim.validate(C, &next).unwrap();
    }
}
