use super::*;

fn two_cities(start: &Simulator, actor: PlayerId) -> (NpcDriver, Simulator, CityId) {
    let (peace, a) = setup(start, actor);
    let (peace, b) = setup(&peace, actor);
    let mut npc = NpcDriver::new();
    let map = observe(&mut npc, &peace);
    for city in [a, b] {
        assert!(map.connected(Key { owner: ROME, city }));
    }
    let sim = edit(&peace, |w| {
        w.set_turn(peace.state().turn() + 1);
        w.set_war(actor, ROME, true);
        w.change_war_score_q8(actor, ROME, 4000 * 256);
    });
    observe(&mut npc, &sim);
    allocate(&mut npc, &sim, &[]);
    let f = force(&npc, actor).unwrap();
    assert!(f.locked());
    let spare = if f.proposal.target == a { b } else { a };
    (npc, sim, spare)
}

fn resume(npc: &NpcDriver) -> NpcDriver {
    let bytes = bincode::serialize(npc.state()).unwrap();
    NpcDriver::from_state(bincode::deserialize(&bytes).unwrap())
}

#[test]
fn lost_objective_redirects_locked_units_from_the_previous_target_on_both_seats() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, spare) = two_cities(&start, actor);
        let old = force(&npc, actor).unwrap().clone();
        let live = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.transfer_city(old.proposal.target, QIN);
        });
        observe(&mut npc, &live);
        let b = force(&npc, actor).unwrap().backup.unwrap();
        assert_eq!(
            (b.target, b.rally, b.operation),
            (spare, old.proposal.plot, old.proposal.operation)
        );
        let mut restored = resume(&npc);
        let mut rng = live.state().rng().policy;
        let mut replay = rng;
        let mut live = live;
        let mut moved = false;
        for _ in 0..95 {
            let cmd = npc.choose_from_simulator(&live, &mut rng);
            assert_eq!(cmd, restored.choose_from_simulator(&live, &mut replay));
            assert_eq!(npc.state(), restored.state());
            let f = force(&npc, actor).unwrap();
            assert_eq!(
                (f.home, f.proposal.target, f.proposal.rally),
                (old.home, spare, old.proposal.plot)
            );
            assert!(f.locked() && f.units.iter().any(|id| old.units.contains(id)));
            if cmd == Command::EndTurn {
                break;
            }
            moved |= matches!(&cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}) if f.units.contains(unit));
            live.execute(actor, cmd).unwrap();
        }
        assert!(moved);
    }
}

#[test]
fn same_enemy_and_definition_can_start_a_second_disjoint_team() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, spare) = two_cities(&start, actor);
        let live = edit(&sim, |w| w.set_turn(sim.state().turn() + 1));
        let proposal = observe(&mut npc, &live).proposal().unwrap();
        let original = force(&npc, actor).unwrap();
        assert_eq!(proposal.target, spare);
        assert_eq!(proposal.operation, original.proposal.operation);
        allocate(&mut npc, &live, &[]);
        let teams = npc.state().seats[actor.index()]
            .operations
            .iter()
            .filter_map(|op| {
                if let NpcOperation::Assault(f) = op {
                    Some(f)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(teams.len(), 2);
        assert_ne!(teams[0].proposal.target, teams[1].proposal.target);
        assert!(teams.iter().all(|f| !f.units.is_empty()));
        assert!(teams[0].units.iter().all(|id| !teams[1].units.contains(id)));
        let peace = edit(&live, |w| w.set_war(actor, ROME, false));
        npc.choose_from_simulator(&peace, &mut peace.state().rng().policy.clone());
        assert!(force(&npc, actor).is_none());
        assert!(
            npc.state().seats[actor.index()]
                .development
                .assaults
                .is_empty()
        );
    }
}

#[test]
fn delayed_sighting_rechecks_the_breach_without_leaking_an_unseen_forecast() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, id) = war(&start, actor);
        allocate(&mut npc, &sim, &[]);
        let old = force(&npc, actor).unwrap().clone();
        let goal = old.proposal.plot;
        let hidden = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.player_mut(ROME).unwrap().set_highest_melee_strength(100);
            w.edit_city(id, |c| {
                c.outer_max_hp = 200;
                c.outer_hp = 200;
            });
        });
        assert!(
            observe(&mut npc, &hidden)
                .reports
                .iter()
                .find(|r| r.key.city == old.proposal.target)
                .unwrap()
                .walled()
        );
        let v = PlayerView::from_simulator(&hidden, actor).unwrap();
        assert!(v.assault_site(goal).is_none());
        npc.state.seat_mut(actor).check_assaults(&v);
        assert_eq!(force(&npc, actor).unwrap().units, old.units);
        let seen = edit(&hidden, |w| {
            w.update_player_sight(actor, |vis, _, _| {
                vis.visible.insert(goal.index());
            })
        });
        let mut replay = resume(&npc);
        let mut rng = seen.state().rng().policy;
        let mut other = rng;
        assert_eq!(
            npc.choose_from_simulator(&seen, &mut rng),
            replay.choose_from_simulator(&seen, &mut other)
        );
        assert!(force(&npc, actor).is_none());
        assert_eq!(npc.state(), replay.state());
    }
}

#[test]
fn siege_links_its_own_ram_and_keeps_the_team_after_the_wall_falls() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, city) = war(&start, actor);
        let mut ram = UnitId::NONE;
        let ids = sim.stock_ids();
        let mut sim = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 100;
            });
            let units = &sim.state().players().get(actor).unwrap().units;
            w.edit_unit(units[0], |u| u.kind = ids.archer);
            let mut support = *sim.state().units().get(units[1]).unwrap();
            support.kind = ids.battering_ram;
            ram = w.spawn_unit(support);
        });
        let mut rng = sim.state().rng().policy;
        let mut paired = false;
        for _ in 0..85 {
            let cmd = npc.choose_from_simulator(&sim, &mut rng);
            if let Command::Movement(MovementOrder::Escort { guard, charge }) = cmd
                && charge == ram
            {
                let f = force(&npc, actor).unwrap();
                assert!(
                    f.proposal.operation.siege()
                        && f.units.contains(&guard)
                        && f.units.contains(&charge)
                );
                paired = true;
            }
            if cmd == Command::EndTurn {
                break;
            }
            sim.execute(actor, cmd).unwrap();
            if paired {
                break;
            }
        }
        assert!(paired, "{actor:?} {:?}", force(&npc, actor));
        let later = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.edit_city(city, |c| c.outer_hp = 0);
        });
        observe(&mut npc, &later);
        allocate(&mut npc, &later, &[]);
        let f = force(&npc, actor).unwrap();
        assert!(f.proposal.operation.siege() && f.units.contains(&ram));
        let lost = edit(&later, |w| w.set_war(actor, ROME, false));
        npc.choose_from_simulator(&lost, &mut rng);
        assert!(force(&npc, actor).is_none());
    }
}

#[test]
fn assault_protects_a_wounded_veteran_before_marching_and_replays_the_followup() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = war(&start, actor);
        allocate(&mut npc, &sim, &[]);
        let f = force(&npc, actor).unwrap();
        let veteran = f
            .units
            .iter()
            .copied()
            .find(|&id| {
                let u = sim.state().units().get(id).unwrap();
                u.kind == sim.stock_ids().warrior && u.plot != f.proposal.rally
            })
            .unwrap();
        let mut sim = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.edit_unit(veteran, |u| {
                u.hp = 34;
                u.xp = 150;
            });
        });
        let mut rng = sim.state().rng().policy;
        let mut promoted = false;
        for _ in 0..90 {
            let cmd = npc.choose_from_simulator(&sim, &mut rng);
            if cmd == Command::EndTurn {
                break;
            }
            let promotion = matches!(cmd,Command::Unit(c6_sim::UnitOrder::PromoteUnit{unit,..}) if unit==veteran);
            sim.execute(actor, cmd).unwrap();
            if promotion {
                assert!(force(&npc, actor).unwrap().units.contains(&veteran));
                let mut other = resume(&npc);
                let mut seed = rng;
                assert_eq!(
                    npc.choose_from_simulator(&sim, &mut rng),
                    other.choose_from_simulator(&sim, &mut seed)
                );
                assert_eq!(npc.state(), other.state());
                promoted = true;
                break;
            }
        }
        assert!(promoted, "{actor:?} {:?}", force(&npc, actor));
    }
}

#[test]
fn an_overmatched_march_switches_before_reinforcing_and_retains_the_old_clock() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, spare) = two_cities(&start, actor);
        let old = force(&npc, actor).unwrap().clone();
        let start_turn = sim.state().turn();
        for op in &mut npc.state.seat_mut(actor).operations {
            if let NpcOperation::Assault(f) = op {
                f.stage = AssaultStage::March(start_turn);
            }
        }
        let next = edit(&sim, |w| {
            w.set_turn(start_turn + 1);
            let mut u = *sim.state().units().get(old.units[0]).unwrap();
            u.owner = ROME;
            u.kind = sim.stock_ids().catapult;
            let board = sim.state().board();
            for plot in board
                .geometry()
                .neighborhood(old.proposal.plot, 3)
                .filter(|&p| {
                    board.is_passable_land(p)
                        && !board.has_structure(p)
                        && !sim.state().units().iter().any(|(_, a)| a.plot == p)
                })
                .take(12)
            {
                u.plot = plot;
                w.spawn_unit(u);
                w.update_player_sight(actor, |vis, _, _| {
                    vis.discovered.insert(plot.index());
                    vis.visible.insert(plot.index());
                });
            }
        });
        observe(&mut npc, &next);
        assert_eq!(force(&npc, actor).unwrap().backup.unwrap().target, spare);
        allocate(&mut npc, &next, &[]);
        let f = force(&npc, actor).unwrap();
        assert_eq!(f.proposal.target, spare);
        assert_eq!(f.proposal.rally, old.proposal.plot);
        assert!(f.stage == AssaultStage::March(start_turn) || f.stage == AssaultStage::Attack);
    }
}

#[test]
fn operation_escort_continuation_checks_both_members_after_a_saved_move() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, city) = war(&start, actor);
        let ids = sim.stock_ids();
        let units = &sim.state().players().get(actor).unwrap().units;
        let home = sim.state().players().get(actor).unwrap().capital;
        let center = sim.state().cities().get(home).unwrap().plot;
        let board = sim.state().board();
        let p = board
            .geometry()
            .neighborhood(center, 2)
            .find(|&p| {
                board.is_passable_land(p)
                    && !board.has_structure(p)
                    && !sim.state().units().iter().any(|(_, a)| a.plot == p)
                    && units[1..].iter().any(|&id| {
                        board
                            .geometry()
                            .distance(sim.state().units().get(id).unwrap().plot, p)
                            == 1
                    })
            })
            .unwrap();
        let mut ram = UnitId::NONE;
        let mut sim = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 100;
            });
            w.edit_unit(units[0], |u| u.kind = ids.archer);
            let mut support = *sim.state().units().get(units[1]).unwrap();
            support.kind = ids.battering_ram;
            support.plot = p;
            ram = w.spawn_unit(support);
            w.update_player_sight(actor, |vis, _, _| {
                vis.discovered.insert(p.index());
                vis.visible.insert(p.index());
            });
        });
        let mut rng = sim.state().rng().policy;
        for _ in 0..90 {
            let cmd = npc.choose_from_simulator(&sim, &mut rng);
            assert_ne!(cmd, Command::EndTurn);
            let arrived = matches!(cmd,Command::Movement(MovementOrder::MoveUnit{to,..}|MovementOrder::MoveVia{destination:to,..}) if to==p);
            sim.execute(actor, cmd).unwrap();
            if arrived {
                break;
            }
        }
        assert_eq!(
            npc.state().seats[actor.index()].activation.phase(),
            crate::npc::ActivationPhase::Economy
        );
        let mut restored = resume(&npc);
        let mut interrupted = resume(&npc);
        let mut recalled = resume(&npc);
        let mut seed = rng;
        let cmd = npc.choose_from_simulator(&sim, &mut rng);
        assert_eq!(cmd, restored.choose_from_simulator(&sim, &mut seed));
        assert!(
            matches!(cmd,Command::Movement(MovementOrder::Escort{charge,..}) if charge==ram),
            "{actor:?} {cmd:?}"
        );
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let seat = recalled.state.seat_mut(actor);
        for op in &mut seat.operations {
            if let NpcOperation::Assault(f) = op {
                f.units.retain(|&id| id != ram);
            }
        }
        assert!(
            seat.activation
                .next_pending(&v, &mut Default::default(), &seat.operations)
                .is_none()
        );
        let peace = edit(&sim, |w| w.set_war(actor, ROME, false));
        // A free tactical support can independently choose the same
        // guard later. Check the suspended operation before that pass.
        let v = PlayerView::from_simulator(&peace, actor).unwrap();
        let seat = interrupted.state.seat_mut(actor);
        seat.check_assaults(&v);
        assert!(
            seat.activation
                .next_pending(&v, &mut Default::default(), &seat.operations)
                .is_none()
        );

        assert!(!seat.activation.available(ram));
        // A destroyed controller releases the untouched charge. The
        // guard already received a movement request and cannot be hired.
        let Command::Movement(MovementOrder::Escort { guard, .. }) = cmd else {
            unreachable!()
        };
        assert!(
            seat.attack_cities(&v, &mut Default::default(), &mut Default::default())
                .is_none()
        );
        assert!(seat.activation.available(ram));
        assert!(!seat.activation.available(guard));
        assert!(force(&interrupted, actor).is_none());
        sim.execute(actor, cmd).unwrap();
    }
}

mod concurrent;

mod staging;

#[test]
fn siege_recruits_linked_partners_in_id_order_then_forms_the_team_after_restore() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, city) = war(&start, actor);
        let ids = sim.stock_ids();
        let mut ram = UnitId::NONE;
        let units = &sim.state().players().get(actor).unwrap().units;
        let guard = units[1];
        let mut sim = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 100;
            });
            w.edit_unit(units[0], |u| u.kind = ids.archer);
            let mut support = *sim.state().units().get(guard).unwrap();
            support.kind = ids.battering_ram;
            ram = w.spawn_unit(support);
            w.link_escort(guard, ram);
        });
        let mut rng = sim.state().rng().policy;
        let mut separated = false;
        let mut paired = false;
        for _ in 0..85 {
            let mut copy = resume(&npc);
            let mut seed = rng;
            let cmd = npc.choose_from_simulator(&sim, &mut rng);
            assert_eq!(cmd, copy.choose_from_simulator(&sim, &mut seed));
            assert_eq!(npc.state(), copy.state());
            assert_eq!(rng, seed);
            match cmd {
                Command::Movement(MovementOrder::BreakEscort { unit }) => {
                    assert!(!separated);
                    assert_eq!(unit, ram);
                    let f = force(&npc, actor).unwrap();
                    assert!(f.units.contains(&guard) && f.units.contains(&ram));
                    separated = true;
                }
                Command::Movement(MovementOrder::Escort { charge, .. }) if charge == ram => {
                    assert!(separated);
                    paired = true;
                }
                Command::EndTurn => break,
                _ => {}
            }
            sim.execute(actor, cmd).unwrap();
        }
        assert!(
            separated && paired,
            "{actor:?} {separated} {paired} {:?}",
            force(&npc, actor)
        );
    }
}
