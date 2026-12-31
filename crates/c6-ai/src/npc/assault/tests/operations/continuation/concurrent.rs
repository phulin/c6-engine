use super::*;
use c6_core::UnitKind;
use c6_sim::{DiplomacyOrder, UnitOrder};

fn teams(npc: &NpcDriver, actor: PlayerId) -> Vec<&AssaultForce> {
    let mut all = npc.state().seats[actor.index()]
        .operations
        .iter()
        .filter_map(|op| match op {
            NpcOperation::Assault(f) => Some(f),
            _ => None,
        })
        .collect::<Vec<_>>();
    all.sort_by_key(|f| f.slot);
    all
}

fn concurrent(start: &Simulator, actor: PlayerId) -> (NpcDriver, Simulator, UnitId) {
    let (mut npc, sim, _) = two_cities(start, actor);
    let next = edit(&sim, |w| w.set_turn(sim.state().turn() + 1));
    observe(&mut npc, &next);
    // Explicitly seed a second controller to exercise the loan and refit
    // logic. A stock city-state cannot start two assaults on its own.
    let seat = npc.state.seat_mut(actor);
    let i = seat
        .operations
        .iter()
        .position(|op| matches!(op, NpcOperation::Assault(_)))
        .unwrap();
    let first = seat.operations.remove(i);
    seat.start_assault(&PlayerView::from_simulator(&next, actor).unwrap());
    seat.operations.insert(i, first);
    allocate(&mut npc, &next, &[]);
    let forces = teams(&npc, actor);
    assert_eq!(forces.len(), 2);
    let veteran = forces[1]
        .units
        .iter()
        .copied()
        .find(|&id| {
            let u = next.state().units().get(id).unwrap();
            u.kind == UnitKind::Warrior && u.plot != forces[1].proposal.rally
        })
        .unwrap();
    let sim = edit(&next, |w| {
        w.set_turn(next.state().turn() + 1);
        for f in forces {
            for &id in &f.units {
                {
                    w.set_unit_movement(id, MovementPoints::from_whole(2));
                    w.set_unit_has_moved(id, false);
                    w.set_unit_attacks_remaining(id, 1);
                    if id == veteran {
                        w.set_unit_hp(id, 34);
                        w.set_unit_xp(id, 150);
                    }
                }
            }
        }
    });
    (npc, sim, veteran)
}

// CanAlphaStrikeCity bypasses recovery when the team can take half the
// garrison HP this turn. Leave only the wounded veteran able to act on
// the second team so the test exercises recovery regardless of approach.
fn awaiting_recovery(start: &Simulator, actor: PlayerId) -> (NpcDriver, Simulator, UnitId) {
    let (npc, sim, veteran) = concurrent(start, actor);
    let second = teams(&npc, actor)[1];
    let sim = edit(&sim, |w| {
        for &id in &second.units {
            if id != veteran {
                w.set_unit_movement(id, MovementPoints::ZERO);
            }
        }
    });
    (npc, sim, veteran)
}

fn mover(cmd: &Command) -> Option<UnitId> {
    match *cmd {
        Command::Movement(
            MovementOrder::MoveUnit { unit, .. }
            | MovementOrder::MoveVia { unit, .. }
            | MovementOrder::MoveTo { unit, .. },
        ) => Some(unit),
        _ => None,
    }
}

#[test]
fn whole_tree_deploys_before_the_other_trees_recovery_and_resumes_after_a_loss() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, mut sim, veteran) = awaiting_recovery(&start, actor);
        // Allocation order is independent of the storage order.
        npc.state.seat_mut(actor).operations.reverse();
        let first = teams(&npc, actor)[0].clone();
        let mut checkpoint = None;
        let mut promoted = false;
        let mut moved = Vec::new();
        for _ in 0..120 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            if let Some(ref mut replay) = checkpoint {
                let replay: &mut NpcDriver = replay;
                assert_eq!(decision, replay.decide(&sim));
                assert_eq!(npc.state(), replay.state());
            }
            if cmd == Command::EndTurn {
                break;
            }
            let mut casualty = None;
            if let Some(id) = mover(&cmd).filter(|id| first.units.contains(id)) {
                assert!(!promoted);
                if checkpoint.is_none() {
                    casualty = first.units.iter().copied().find(|&other| other != id);
                    checkpoint = Some(resume(&npc));
                }
                moved.push(id);
            }
            if matches!(cmd,Command::Unit(UnitOrder::PromoteUnit{unit,..}) if unit==veteran) {
                assert!(!moved.is_empty());
                assert!(!promoted);
                promoted = true;
            }
            sim.execute_decision(actor, decision).unwrap();
            if let Some(dead) = casualty {
                sim = edit(&sim, |w| {
                    w.remove_unit(dead);
                });
            }
        }
        assert!(
            promoted && !moved.is_empty(),
            "{actor:?} {moved:?} {:?}",
            teams(&npc, actor)
        );
        let seat = &npc.state().seats[actor.index()];
        for &unit in &sim.state().players().get(actor).unwrap().units {
            assert!(
                seat.operations
                    .iter()
                    .filter(|o| o.members().contains(&unit))
                    .count()
                    <= 1
            );
        }
    }
}

#[test]
fn second_controller_keeps_its_guard_when_the_first_recruits_a_linked_support() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, guard) = concurrent(&start, actor);
        let mut ram = UnitId::NONE;
        let mut sim = edit(&sim, |w| {
            let mut u = *sim.state().units().get(guard).unwrap();
            u.kind = UnitKind::BatteringRam;
            u.hp = 100;
            u.xp = 0;
            ram = w.spawn_unit(u);
            w.link_escort(guard, ram);
        });
        let first = teams(&npc, actor)[0].slot;
        for op in &mut npc.state.seat_mut(actor).operations {
            if let NpcOperation::Assault(f) = op
                && f.slot == first
            {
                f.units.push(ram);
            }
        }
        let mut separated = false;
        for _ in 0..100 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            if cmd == Command::EndTurn {
                break;
            }
            if matches!(cmd, Command::Movement(MovementOrder::BreakEscort { .. })) {
                assert_eq!(
                    cmd,
                    Command::Movement(MovementOrder::BreakEscort { unit: ram })
                );
                assert!(!separated);
                separated = true;
            }
            if mover(&cmd).is_some_and(|id| id == guard || id == ram) {
                assert!(separated);
            }
            sim.execute_decision(actor, decision).unwrap();
        }
        assert!(separated);
        assert!(sim.state().units().get(guard).unwrap().escort.is_none());
    }
}

#[test]
fn levy_replaces_both_rosters_and_only_returned_ids_can_march_again() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = concurrent(&start, actor);
        let mut sim = sim;
        let before = teams(&npc, actor)
            .into_iter()
            .flat_map(|f| f.units.iter().copied())
            .collect::<Vec<_>>();
        for _ in 0..80 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            assert_ne!(cmd, Command::EndTurn);
            let moved = mover(&cmd).is_some_and(|id| before.contains(&id));
            sim.execute_decision(actor, decision).unwrap();
            if moved {
                break;
            }
        }
        let mut sim = edit(&sim, |w| {
            w.set_active_player(QIN);
            w.add_envoys(QIN, actor, 5);
            w.set_gold(QIN, 500_000);
            c6_sim::visibility::refresh_all(w);
        });
        sim.execute(
            QIN,
            Command::Diplomacy(DiplomacyOrder::Levy { city_state: actor }),
        )
        .unwrap();
        let borrowed = sim.state().diplomacy().levies()[0].units.clone();
        let returned = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 31);
            c6_sim::diplomacy::levy::settle(w);
            w.set_active_player(actor);
            c6_sim::visibility::refresh_all(w);
        });
        let units = &returned.state().players().get(actor).unwrap().units;
        assert!(
            units
                .iter()
                .all(|id| !before.contains(id) && !borrowed.contains(id))
        );
        let mut copy = resume(&npc);
        // ChangeOwner spends replacement movement. Begin the provider's
        // following activation with its returned cohort ready to act.
        let mut sim = edit(&returned, |w| {
            w.set_turn(returned.state().turn() + 1);
            for &id in units {
                w.set_unit_movement(id, MovementPoints::from_whole(2));
                w.set_unit_acted(id, false);
                w.set_unit_has_moved(id, false);
                w.set_unit_attacks_remaining(id, 1);
            }
        });
        let mut moved = false;
        for _ in 0..120 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            assert_eq!(decision, copy.decide(&sim));
            assert_eq!(npc.state(), copy.state());
            if cmd == Command::EndTurn {
                break;
            }
            let forces = teams(&npc, actor);
            moved |= mover(&cmd).is_some_and(|id| forces.iter().any(|f| f.units.contains(&id)));
            assert!(
                forces
                    .iter()
                    .flat_map(|f| &f.units)
                    .all(|id| !borrowed.contains(id) && !before.contains(id))
            );
            sim.execute_decision(actor, decision).unwrap();
        }
        assert!(moved, "{actor:?} {:?}", teams(&npc, actor));
    }
}

#[test]
fn visible_transfer_discards_only_the_interrupted_march() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, mut sim, veteran) = awaiting_recovery(&start, actor);
        let first = teams(&npc, actor)[0].clone();
        let mut ordered = None;
        for _ in 0..80 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            assert_ne!(cmd, Command::EndTurn);
            ordered = mover(&cmd).filter(|id| first.units.contains(id));
            sim.execute_decision(actor, decision).unwrap();
            if ordered.is_some() {
                break;
            }
        }
        let ordered = ordered.unwrap();
        let mut sim = edit(&sim, |w| {
            w.transfer_city(first.proposal.target, QIN);
            w.set_plot_visible(actor, first.proposal.plot, true);
        });
        let mut copy = resume(&npc);
        let mut promoted = false;
        for _ in 0..100 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            assert_eq!(decision, copy.decide(&sim));
            assert_eq!(npc.state(), copy.state());
            assert!(
                teams(&npc, actor)
                    .iter()
                    .all(|f| f.proposal.target != first.proposal.target)
            );
            // The issuing unit has been processed. Other members stay
            // reserved until all priority-three trees have run. Only a
            // subsequent tactical job can issue them a fresh move.
            assert_ne!(mover(&cmd), Some(ordered));
            assert!(
                teams(&npc, actor)
                    .iter()
                    .all(|f| f.units.iter().all(|id| !first.units.contains(id)))
            );
            if mover(&cmd).is_some_and(|id| first.units.contains(&id)) {
                assert!(
                    npc.state().seats[actor.index()].activation.phase()
                        >= crate::npc::ActivationPhase::Combat
                );
            }
            if cmd == Command::EndTurn {
                break;
            }
            promoted |=
                matches!(cmd,Command::Unit(UnitOrder::PromoteUnit{unit,..}) if unit==veteran);
            sim.execute_decision(actor, decision).unwrap();
        }
        assert!(promoted);
        assert_eq!(teams(&npc, actor).len(), 1);
        // The next tree reuses the retired physical slot.
        assert_eq!(npc.state.seat_mut(actor).controllers.create(), first.slot);
    }
}

#[test]
fn only_an_unprocessed_single_can_be_borrowed_from_a_lower_bid() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (npc, sim, _) = concurrent(&start, actor);
        let receiver = teams(&npc, actor)[0].slot;
        let donor = teams(&npc, actor)[1].clone();
        let guard = donor.units[0];
        let sim = edit(&sim, |w| {
            let mut support = *sim.state().units().get(guard).unwrap();
            support.kind = UnitKind::BatteringRam;
            let ram = w.spawn_unit(support);
            w.link_escort(guard, ram);
        });
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        for (stage, lower, borrow) in [
            (AssaultStage::Assemble, true, true),
            (AssaultStage::Assemble, false, false),
            (AssaultStage::March(sim.state().turn()), true, false),
        ] {
            let mut driver = resume(&npc);
            let seat = driver.state.seat_mut(actor);
            for op in &mut seat.operations {
                if let NpcOperation::Assault(f) = op {
                    if f.slot == receiver {
                        f.proposal.value_q8 = 1024;
                        f.units.truncate(1);
                    } else {
                        f.stage = stage;
                        f.proposal.value_q8 = if lower { 768 } else { 1024 };
                    }
                }
            }
            seat.activation.done = view
                .units_in_slot_order()
                .filter_map(|(id, _)| {
                    (!donor.units.contains(&id) || Some(&id) == donor.units.last()).then_some(id)
                })
                .collect();
            seat.muster(&view, receiver);
            let forces = teams(&driver, actor);
            assert_eq!(forces.len(), 2);
            assert_eq!(
                forces[0].units.iter().any(|id| donor.units.contains(id)),
                borrow
            );
            assert!(forces[1].units.contains(&guard));
            assert!(forces[1].units.contains(donor.units.last().unwrap()));
            assert!(
                forces[0]
                    .units
                    .iter()
                    .all(|id| !forces[1].units.contains(id))
            );
        }
    }
}

#[test]
fn attack_pass_revalidates_after_a_visible_march_to_a_second_objective() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = concurrent(&start, actor);
        let first = teams(&npc, actor)[0].clone();
        let target = first.proposal.plot;
        let board = sim.state().board();
        let fighter = first
            .units
            .iter()
            .copied()
            .find(|&id| sim.state().units().get(id).unwrap().kind == UnitKind::Warrior)
            .unwrap();
        let approach = board
            .geometry()
            .neighbors_raw(target)
            .into_iter()
            .find(|&p| {
                p.is_some()
                    && board.is_passable_land(p)
                    && !sim.state().units().iter().any(|(_, u)| u.plot == p)
            })
            .unwrap();
        let mut sim = edit(&sim, |w| {
            w.move_unit(fighter, approach);
            c6_sim::visibility::refresh_all(w);
        });
        let mut attacked = false;
        for _ in 0..125 {
            let mut replay = resume(&npc);
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            assert_eq!(decision, replay.decide(&sim));
            assert_eq!(npc.state(), replay.state());
            if cmd == Command::EndTurn {
                break;
            }
            if let Command::Movement(MovementOrder::AttackMove {
                unit: attacker,
                destination: plot,
            }) = cmd
                && plot == target
            {
                assert!(first.units.contains(&attacker));
                attacked = true;
            }
            sim.execute_decision(actor, decision).unwrap();
        }
        assert!(attacked, "{actor:?} {:?}", teams(&npc, actor));
    }
}

mod refits;
mod training;
