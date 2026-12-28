use super::*;
use crate::npc::{
    production::{EconomicActivation, Request},
    tactics::Progress,
};
use c6_sim::CityOrder;
use c6_state::ProductionItem;

#[test]
fn winning_controller_alone_receives_the_queued_unit_before_recruitment() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = concurrent(&start, actor);
        let city = sim.state().players().get(actor).unwrap().capital;
        let kind = sim.stock_ids().warrior;
        let mut sim = edit(&sim, |w| {
            w.edit_city(city, |c| {
                c.queue.clear();
                c.production_overflow = 3900;
            });
            w.player_mut(actor).unwrap().set_gold(0);
        });
        let seat = npc.state.seat_mut(actor);
        seat.activation = crate::npc::Activation::new(sim.state().turn());
        seat.activation.progress = Progress::Economy(EconomicActivation::Cities {
            pending: vec![(
                city,
                sim.state().cities().get(city).unwrap().ownership_generation,
            )],
            stage: Default::default(),
        });
        for op in &mut seat.operations {
            if let NpcOperation::Assault(f) = op {
                f.stage = AssaultStage::Assemble;
                f.request = Some(kind);
                seat.development.assaults.push(Request {
                    slot: f.slot,
                    kind,
                    bid: (100000 + f.slot as i32) * 256,
                });
            }
        }
        seat.development.assaults.sort_by_key(|r| r.slot);
        let winner = seat.development.assaults[1].slot;
        let decision = npc.decide(&sim);
        let cmd = decision.command().clone();
        assert_eq!(
            cmd,
            Command::City(CityOrder::SetProduction {
                city,
                item: ProductionItem::Unit(kind)
            })
        );
        sim.execute_decision(actor, decision).unwrap();
        assert!(
            npc.state().seats[actor.index()]
                .development
                .working(winner, kind)
        );
        let mut copy = resume(&npc);
        let delivered = edit(&sim, |w| {
            let mut grant = *sim
                .state()
                .units()
                .get(teams(&npc, actor)[0].units[0])
                .unwrap();
            grant.kind = kind;
            w.spawn_unit(grant);
            assert_eq!(
                economy::credit_production(sim.rules(), w, sim.runtime(), city, 100000),
                Some(ProductionItem::Unit(kind))
            );
        });
        let reports = &delivered
            .state()
            .players()
            .get(actor)
            .unwrap()
            .training_reports;
        let &(origin, trained, id) = reports.last().unwrap();
        assert_eq!((origin, trained), (city, kind));
        let lost = edit(&delivered, |w| {
            w.remove_unit(id);
        });
        let mut casualty = resume(&npc);
        casualty
            .state
            .seat_mut(actor)
            .check_assaults(&PlayerView::from_simulator(&lost, actor).unwrap());
        assert!(
            teams(&casualty, actor)
                .iter()
                .all(|f| !f.units.contains(&id))
        );
        let v = PlayerView::from_simulator(&delivered, actor).unwrap();
        for driver in [&mut npc, &mut copy] {
            let seat = driver.state.seat_mut(actor);
            seat.check_assaults(&v);
            seat.check_assaults(&v);
            assert_eq!(seat.development.assaults.len(), 1);
            assert_ne!(seat.development.assaults[0].slot, winner);
            assert!(!seat.development.working(winner, kind));
            for f in teams(driver, actor) {
                assert_eq!(
                    f.units.iter().filter(|&&unit| unit == id).count(),
                    usize::from(f.slot == winner)
                );
            }
        }
        assert_eq!(npc.state(), copy.state());
    }
}

#[test]
fn both_minor_seats_resume_mixed_raid_defense_after_a_loss_and_enemy_relocation() {
    use c6_state::Player;
    let start = duel();
    let s = start.state();
    let barb = s
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    let rules = start.rules();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let home = s
            .cities()
            .get(s.players().get(actor).unwrap().capital)
            .unwrap()
            .plot;
        let b = s.board();
        let plots = b
            .geometry()
            .neighborhood(home, 3)
            .filter(|&p| {
                b.is_passable_land(p)
                    && b.district(p).is_none()
                    && !s.units().iter().any(|(_, u)| u.plot == p)
            })
            .take(7)
            .collect::<Vec<_>>();
        let mut intruder = UnitId::NONE;
        let mut sim = edit(&start, |w| {
            let free = w.add_player(Player::new(
                PlayerId::NONE,
                "Independent".into(),
                PlayerKind::FreeCities,
                b.plot_count(),
                rules.techs.len(),
                rules.civics.len(),
                rules.units.len(),
                rules.resources.len(),
                start.stock_ids().chiefdom,
            ));
            w.set_active_player(actor);
            w.set_war(actor, free, true);
            let mut troop = *s
                .units()
                .iter()
                .find(|(_, u)| u.kind == start.stock_ids().warrior)
                .unwrap()
                .1;
            troop.has_moved = false;
            troop.movement = MovementPoints::from_whole(2);
            troop.attacks_remaining = 1;
            for (i, owner) in [barb, free, barb, actor, actor, actor]
                .into_iter()
                .enumerate()
            {
                troop.owner = owner;
                troop.plot = plots[i];
                troop.kind = if i < 3 {
                    start.stock_ids().catapult
                } else {
                    start.stock_ids().archer
                };
                let id = w.spawn_unit(troop);
                if owner == free {
                    intruder = id
                }
            }
            let mut rt = c6_sim::SimRuntime::rebuild(w.state());
            c6_sim::visibility::refresh_all(rules, w, &mut rt);
        });
        let mut npc = NpcDriver::new();
        let mut checkpoint: Option<NpcDriver> = None;
        let mut finished = false;
        for _ in 0..96 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            if let Some(copy) = &mut checkpoint {
                assert_eq!(decision, copy.decide(&sim));
                assert_eq!(npc.state(), copy.state());
            }
            if cmd == Command::EndTurn {
                finished = true;
                break;
            }
            let field = matches!(cmd, Command::Combat(_) | Command::Movement(_));
            sim.execute_decision(actor, decision).unwrap();
            if field && checkpoint.is_none() {
                let seat = &npc.state().seats[actor.index()];
                assert!(seat.observations.iter().any(|s| s.owner() == barb));
                assert!(seat.observations.iter().any(|s| s.unit() == intruder));
                let casualty = seat
                    .operations
                    .iter()
                    .find_map(|o| match o {
                        NpcOperation::Relief { units, .. } => units
                            .iter()
                            .copied()
                            .find(|&id| sim.state().units().get(id).is_some()),
                        _ => None,
                    })
                    .unwrap();
                checkpoint = Some(resume(&npc));
                sim = edit(&sim, |w| {
                    w.remove_unit(casualty);
                    if w.state().units().get(intruder).is_some() {
                        w.move_unit(intruder, plots[6]);
                    }
                    let mut rt = c6_sim::SimRuntime::rebuild(w.state());
                    c6_sim::visibility::refresh_all(rules, w, &mut rt);
                });
            }
        }
        assert!(finished && checkpoint.is_some());
    }
}

#[test]
fn prior_reinforcement_purchase_completes_before_queueing_without_claiming_the_unit() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = concurrent(&start, actor);
        let city = sim.state().players().get(actor).unwrap().capital;
        let center = sim.state().cities().get(city).unwrap().plot;
        let kind = sim.stock_ids().warrior;
        let mut sim = edit(&sim, |w| {
            for (uid, _) in sim.state().units().iter().filter(|(_, u)| u.plot == center) {
                w.remove_unit(uid);
            }
            w.edit_city(city, |c| c.queue.clear());
            w.player_mut(actor).unwrap().set_gold(100000);
        });
        let seat = npc.state.seat_mut(actor);
        seat.activation = crate::npc::Activation::new(sim.state().turn());
        seat.activation.city_activations.push((
            city,
            sim.state().cities().get(city).unwrap().ownership_generation,
        ));
        seat.activation.progress = Progress::Economy(EconomicActivation::Allocate);
        seat.development.assaults.clear();
        let slot = seat
            .operations
            .iter_mut()
            .find_map(|op| {
                if let NpcOperation::Assault(f) = op {
                    f.stage = AssaultStage::Assemble;
                    f.request = Some(kind);
                    Some(f.slot)
                } else {
                    None
                }
            })
            .unwrap();
        seat.development.assaults.push(Request {
            slot,
            kind,
            bid: 100000 * 256,
        });
        let decision = npc.decide(&sim);
        let cmd = decision.command().clone();
        assert_eq!(
            cmd,
            Command::City(CityOrder::PurchaseGold {
                city,
                item: ProductionItem::Unit(kind)
            })
        );
        sim.execute_decision(actor, decision).unwrap();
        let mut cold = resume(&npc);
        let decision = npc.decide(&sim);
        assert_eq!(decision, cold.decide(&sim));
        assert_eq!(npc.state(), cold.state());
        assert!(
            !npc.state().seats[actor.index()]
                .development
                .working(slot, kind)
        );
        assert!(
            teams(&npc, actor)
                .iter()
                .all(|f| f.slot != slot || f.request.is_none())
        );
        sim.execute_decision(actor, decision).unwrap();
    }
}

#[test]
fn duel_foundation_override_survives_lost_receiver_and_checkpoint_through_end_turn() {
    use c6_rules::CityState::{Ayutthaya, Zanzibar};
    use c6_state::ProductionOrder;
    let start = duel();
    for (actor, minor) in [(PlayerId::new(2), Ayutthaya), (PlayerId::new(3), Zanzibar)] {
        let (mut npc, sim, _) = concurrent(&start, actor);
        let (sim, other) = setup(&sim, actor);
        let p = sim.state().players().get(actor).unwrap();
        assert_eq!(p.city_state, Some(minor));
        let city = p.capital;
        let ids = sim.stock_ids();
        let mut sim = edit(&sim, |w| {
            w.transfer_city(other, actor);
            w.player_mut(actor).unwrap().set_gold(0);
            for id in [city, other] {
                w.edit_city(id, |c| {
                    c.founded_turn = sim.state().turn() - 1;
                    c.production_overflow = 3900;
                    c.queue = [ids.builder, ids.slinger]
                        .map(|k| ProductionOrder {
                            item: ProductionItem::Unit(k),
                            progress: 0,
                            fraction: 0,
                            cost: 5000,
                        })
                        .to_vec();
                });
            }
        });
        let seat = npc.state.seat_mut(actor);
        seat.activation = crate::npc::Activation::new(sim.state().turn());
        seat.activation.progress = Progress::Economy(EconomicActivation::Emergency {
            pending: vec![other, city],
            ordered: false,
        });
        seat.development = Default::default();
        for op in &mut seat.operations {
            if let NpcOperation::Assault(f) = op {
                f.stage = AssaultStage::Assemble;
                f.request = Some(ids.warrior);
                seat.development.assaults.push(Request {
                    slot: f.slot,
                    kind: ids.warrior,
                    bid: 100000 * 256,
                });
            }
        }
        seat.development
            .assaults
            .sort_by_key(|r| std::cmp::Reverse(r.slot));
        let winner = seat.development.assaults[0].slot;
        let decision = npc.decide(&sim);
        let first = decision.command().clone();
        assert_eq!(
            first,
            Command::City(CityOrder::CancelProduction { city, index: 1 })
        );
        sim.execute_decision(actor, decision).unwrap();
        // The second receiver disappears before Clear finishes.
        sim = edit(&sim, |w| {
            w.transfer_city(other, QIN);
        });
        let saved = crate::MatchSnapshot {
            state: sim.snapshot(),
            npc_ai: npc.state().clone(),
            policy_rng: sim.state().rng().policy,
        };
        let copy: crate::MatchSnapshot =
            bincode::deserialize(&bincode::serialize(&saved).unwrap()).unwrap();
        let mut restored = NpcDriver::from_state(copy.npc_ai);
        let mut replay = Simulator::from_snapshot(copy.state).with_runtime_verification(true);
        let mut ended = false;
        for n in 0..128 {
            let decision = npc.decide(&sim);
            let cmd = decision.command().clone();
            assert_eq!(decision, restored.decide(&replay));
            assert_eq!(npc.state(), restored.state());
            if n == 0 {
                assert_eq!(
                    cmd,
                    Command::City(CityOrder::CancelProduction { city, index: 0 })
                );
            }
            if n == 1 {
                assert_eq!(
                    cmd,
                    Command::City(CityOrder::SetProduction {
                        city,
                        item: ProductionItem::Unit(ids.warrior)
                    })
                );
                assert!(
                    npc.state().seats[actor.index()]
                        .development
                        .working(winner, ids.warrior)
                );
            }
            if cmd == Command::EndTurn {
                ended = true;
                break;
            }
            sim.execute_decision(actor, decision.clone()).unwrap();
            replay.execute_decision(actor, decision).unwrap();
        }
        assert!(ended);
        assert_eq!(sim.state(), replay.state());
        let stopped = edit(&sim, |w| {
            w.edit_city(city, |c| c.queue.clear());
        });
        let seat = npc.state.seat_mut(actor);
        seat.check_assaults(&PlayerView::from_simulator(&stopped, actor).unwrap());
        assert!(!seat.development.working(winner, ids.warrior));
        assert!(seat.development.assaults.iter().all(|r| r.slot != winner));
    }
}

#[test]
fn lost_training_window_releases_the_request_before_the_defense_pass() {
    let actor = PlayerId::new(2);
    let (mut npc, sim, _) = concurrent(&duel(), actor);
    let city = sim.state().players().get(actor).unwrap().capital;
    let kind = sim.stock_ids().warrior;
    let mut sim = edit(&sim, |w| {
        w.edit_city(city, |c| {
            c.queue.clear();
            c.production_overflow = 3900;
        });
        w.player_mut(actor).unwrap().set_gold(0);
    });
    let seat = npc.state.seat_mut(actor);
    seat.activation = crate::npc::Activation::new(sim.state().turn());
    seat.activation.progress = Progress::Economy(EconomicActivation::Cities {
        pending: vec![(
            city,
            sim.state().cities().get(city).unwrap().ownership_generation,
        )],
        stage: Default::default(),
    });
    let slot = seat
        .operations
        .iter_mut()
        .find_map(|op| {
            if let NpcOperation::Assault(f) = op {
                f.stage = AssaultStage::Assemble;
                f.request = Some(kind);
                Some(f.slot)
            } else {
                None
            }
        })
        .unwrap();
    seat.activation.defense.remember(&seat.operations);
    seat.development.assaults.push(Request {
        slot,
        kind,
        bid: 100000 * 256,
    });
    let mut queued = false;
    for _ in 0..3 {
        let decision = npc.decide(&sim);
        let cmd = decision.command().clone();
        queued = matches!(cmd, Command::City(CityOrder::SetProduction { .. }));
        sim.execute_decision(actor, decision).unwrap();
        if queued {
            break;
        }
    }
    assert!(
        queued
            && npc.state().seats[actor.index()]
                .development
                .working(slot, kind)
    );
    let mut copy = resume(&npc);
    for driver in [&mut npc, &mut copy] {
        let seat = driver.state.seat_mut(actor);
        let request = seat
            .development
            .assaults
            .iter()
            .find(|r| r.slot == slot)
            .unwrap();
        assert_eq!(request.kind, kind);
        seat.activation
            .defense
            .cancel_training(&mut seat.operations, slot, true);
        seat.review_training(&PlayerView::from_simulator(&sim, actor).unwrap());
        assert!(!seat.development.working(slot, kind));
        assert!(
            !seat
                .operations
                .iter()
                .any(|op| matches!(op,NpcOperation::Assault(f) if f.slot==slot))
        );
    }
    assert_eq!(npc.state(), copy.state());
}

#[test]
fn earlier_upgrade_tree_leaves_claimed_units_for_the_later_assault() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, war, _) = war(&start, actor);
        let v = PlayerView::from_simulator(&war, actor).unwrap();
        let seat = npc.state.seat_mut(actor);
        seat.controllers.sync_cities(&v);
        seat.observe_refits(&v);
        let ids = war.stock_ids();
        let home = v.own_city(v.player().capital).unwrap();
        let mut slingers = Vec::new();
        let mut sim = edit(&war, |w| {
            let mut p = w.player_mut(actor).unwrap();
            p.insert_tech(ids.archery);
            p.set_gold(0);
            drop(p);
            // The Move Unit node checks reach before deletion executes.
            // Start the free recruit at its goal to finish the tree now.
            for (id, _) in v.owned_units().filter(|(_, u)| u.plot == home.plot) {
                w.remove_unit(id);
            }
            let other = home
                .territory
                .iter()
                .copied()
                .find(|&p| {
                    p != home.plot
                        && war.state().board().is_passable_land(p)
                        && !war.state().units().iter().any(|(_, u)| u.plot == p)
                })
                .unwrap();
            for plot in [other, home.plot] {
                let mut u = *v.owned_units().next().unwrap().1;
                u.kind = ids.slinger;
                u.plot = plot;
                u.movement = MovementPoints::from_whole(2);
                u.hp = 100;
                slingers.push(w.spawn_unit(u));
            }
        });
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        seat.observe_refits(&v);
        let upgrade = seat.controllers.refits[0];
        seat.activation = crate::npc::Activation::new(v.turn());
        seat.activation.progress = Progress::Economy(EconomicActivation::Defense);
        let assault = seat.schedule_assaults(&v)[0];
        assert!(upgrade < assault);
        for op in &mut seat.operations {
            if let NpcOperation::Assault(f) = op {
                f.units.push(slingers[0]);
            }
        }
        let decision = npc.decide(&sim);
        let first = decision.command().clone();
        assert_eq!(
            first,
            Command::Unit(UnitOrder::Delete { unit: slingers[1] })
        );
        sim.execute_decision(actor, decision).unwrap();
        let mut cold = resume(&npc);
        let decision = npc.decide(&sim);
        assert_eq!(decision, cold.decide(&sim));
        assert_eq!(npc.state(), cold.state());
        assert!(force(&npc, actor).unwrap().units.contains(&slingers[0]));
        assert!(
            npc.state().seats[actor.index()]
                .controllers
                .refits
                .is_empty()
        );
        sim.execute_decision(actor, decision).unwrap();
    }
}
