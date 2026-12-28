use super::*;
use crate::npc::{AssaultForce, AssaultStage, NpcOperation, TacticalOrder};
use c6_core::{MovementPoints, UnitId};
use c6_sim::MovementOrder;

fn war(start: &Simulator, actor: PlayerId) -> (NpcDriver, Simulator, CityId) {
    let (peace, id) = setup(start, actor);
    let mut driver = NpcDriver::new();
    observe(&mut driver, &peace);
    let war = edit(&peace, |w| {
        w.set_turn(peace.state().turn() + 1);
        w.set_war(actor, ROME, true);
        w.change_war_score_q8(actor, ROME, 500 * 256);
        for &unit in &peace.state().players().get(actor).unwrap().units {
            w.edit_unit(unit, |u| {
                u.movement = MovementPoints::from_whole(2);
                u.has_moved = false;
                u.attacks_remaining = 1;
            });
        }
    });
    assert_eq!(observe(&mut driver, &war).proposal().unwrap().target, id);
    (driver, war, id)
}

fn force(npc: &NpcDriver, actor: PlayerId) -> Option<&AssaultForce> {
    npc.state().seats[actor.index()]
        .operations
        .iter()
        .find_map(|op| match op {
            NpcOperation::Assault(f) => Some(f),
            _ => None,
        })
}

#[test]
fn duel_assault_orders_resume_from_the_first_deployment_for_each_minor() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, mut sim, id) = war(&start, actor);
        let mut rng = sim.state().rng().policy;
        let mut saved = None;
        for _ in 0..90 {
            let cmd = npc.choose_from_simulator(&sim, &mut rng);
            if let Some((ref mut restored, ref mut other_rng)) = saved {
                let restored: &mut NpcDriver = restored;
                assert_eq!(cmd, restored.choose_from_simulator(&sim, other_rng));
                assert_eq!(npc.state(), restored.state());
                assert_eq!(rng, *other_rng);
            }
            if let Some(f) = force(&npc, actor) {
                assert_eq!(f.proposal.target, id);
                assert!(f.units.len() >= 5);
                let v = PlayerView::from_simulator(&sim, actor).unwrap();
                let seat = &npc.state().seats[actor.index()];
                for &unit in &f.units {
                    assert!(matches!(
                        TacticalOrder::for_unit(&v, &seat.operations, unit),
                        Some(TacticalOrder::CityAssault(_))
                    ));
                    assert!(!seat.standing.contains(unit));
                    assert_eq!(
                        seat.operations
                            .iter()
                            .filter(|op| op.members().contains(&unit))
                            .count(),
                        1
                    );
                }
                if saved.is_none()
                    && matches!(&cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}|MovementOrder::MoveTo{unit,..}) if f.units.contains(unit))
                {
                    let bytes = bincode::serialize(npc.state()).unwrap();
                    saved = Some((
                        NpcDriver::from_state(bincode::deserialize(&bytes).unwrap()),
                        rng,
                    ));
                }
            }
            if cmd == Command::EndTurn {
                break;
            }
            sim.execute(actor, cmd).unwrap();
        }
        assert!(
            saved.is_some(),
            "no assault deployment for {actor:?}: {:?}",
            force(&npc, actor)
        );
        let f = force(&npc, actor).unwrap();
        for n in 0..4 {
            let next = edit(&sim, |w| {
                w.set_turn(sim.state().turn() + 1);
                match n {
                    0 => w.set_war(actor, ROME, false),
                    1 => {
                        w.transfer_city(id, QIN);
                    }
                    2 => {
                        w.transfer_city(f.home, QIN);
                    }
                    _ => {
                        for &id in &f.units {
                            w.remove_unit(id);
                        }
                    }
                }
            });
            let mut npc = npc.clone();
            observe(&mut npc, &next);
            let v = PlayerView::from_simulator(&next, actor).unwrap();
            npc.state.seat_mut(actor).check_assaults(&v);
            if n == 3 && f.stage == AssaultStage::Assemble {
                assert!(force(&npc, actor).unwrap().units.is_empty())
            } else {
                assert!(force(&npc, actor).is_none())
            }
        }
    }
}

fn allocate(npc: &mut NpcDriver, sim: &Simulator, blocked: &[UnitId]) {
    let v = PlayerView::from_simulator(sim, sim.state().active_player()).unwrap();
    let seat = npc.state.seat_mut(v.actor());
    seat.activation = crate::npc::Activation::new(v.turn());
    seat.activation.done.extend_from_slice(blocked);
    seat.collect_operation_targets(&v, &mut Default::default(), &mut Default::default(), true);
    seat.plan(&v);
    for slot in seat.schedule_assaults(&v) {
        seat.muster(&v, slot);
    }
    seat.controllers.finish(&seat.operations);
}

#[test]
fn unavailable_warriors_require_a_contract_then_reinforcements_lock_the_force() {
    let actor = PlayerId::new(2);
    let (mut npc, sim, _) = war(&duel(), actor);
    let v = PlayerView::from_simulator(&sim, actor).unwrap();
    let available = v
        .owned_units()
        .filter_map(|(id, u)| (u.kind == v.stock_ids().warrior).then_some(id))
        .collect::<Vec<_>>();
    let blocked = &available[3..];
    allocate(&mut npc, &sim, blocked);
    let f = force(&npc, actor).unwrap();
    assert_eq!(f.stage, AssaultStage::Assemble);
    assert!(f.units.iter().all(|id| !blocked.contains(id)));
    assert_eq!(
        npc.state().seats[actor.index()].development.assaults.len(),
        1
    );
    let n = f.units.len();
    allocate(&mut npc, &sim, &[]);
    let f = force(&npc, actor).unwrap();
    assert!(f.units.len() > n && f.locked());
    assert!(
        npc.state().seats[actor.index()]
            .development
            .assaults
            .is_empty()
    );
}

#[test]
fn priority_four_capital_defense_can_recall_locked_troops_before_reinforcement() {
    let actor = PlayerId::new(3);
    let (mut npc, sim, _) = war(&duel(), actor);
    allocate(&mut npc, &sim, &[]);
    let f = force(&npc, actor).unwrap();
    assert!(f.locked());
    let old = f.units.clone();
    let p = f.proposal.rally;
    let next = edit(&sim, |w| {
        w.set_turn(sim.state().turn() + 1);
        // An active assault within five suppresses pressure until the garrison is wounded.
        w.edit_city(f.home, |c| c.hp -= 1);
        let mut u = *sim.state().units().get(old[0]).unwrap();
        u.kind = sim.stock_ids().catapult;
        u.owner = ROME;
        for plot in sim
            .state()
            .board()
            .geometry()
            .neighborhood(p, 2)
            .filter(|&q| {
                q != p
                    && sim.state().board().is_passable_land(q)
                    && !sim.state().units().iter().any(|(_, u)| u.plot == q)
            })
            .take(4)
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
    allocate(&mut npc, &next, &[]);
    let ops = &npc.state().seats[actor.index()].operations;
    assert!(old.iter().any(|&id| NpcOperation::defender(ops, id)));
    assert!(
        old.iter()
            .all(|id| ops.iter().filter(|op| op.members().contains(id)).count() <= 1)
    );
}

#[test]
fn ready_army_reaches_the_center_and_uses_the_normal_attack_command() {
    let actor = PlayerId::new(2);
    let (mut npc, sim, id) = war(&duel(), actor);
    allocate(&mut npc, &sim, &[]);
    let f = force(&npc, actor).unwrap();
    let goal = f.proposal.plot;
    let fighter = f
        .units
        .iter()
        .copied()
        .find(|&i| sim.state().units().get(i).unwrap().kind == sim.stock_ids().warrior)
        .unwrap();
    let board = sim.state().board();
    let to = board
        .geometry()
        .neighbors_raw(goal)
        .into_iter()
        .find(|&q| {
            q.is_some()
                && board.is_passable_land(q)
                && !sim.state().units().iter().any(|(_, u)| u.plot == q)
        })
        .unwrap();
    let mut sim = edit(&sim, |w| {
        w.set_turn(sim.state().turn() + 1);
        w.move_unit(fighter, to);
        let mut rt = c6_sim::SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(sim.rules(), w, &mut rt);
    });
    let mut rng = sim.state().rng().policy;
    for _ in 0..65 {
        let cmd = npc.choose_from_simulator(&sim, &mut rng);
        if let Command::Combat(c6_sim::CombatOrder::Attack { plot, attacker, .. }) = &cmd
            && *plot == goal
        {
            let team = force(&npc, actor).unwrap();
            assert_eq!(team.stage, AssaultStage::Attack);
            assert!(team.units.contains(attacker));
            let before = sim.state().cities().get(id).unwrap().hp;
            sim.execute(actor, cmd).unwrap();
            assert!(sim.state().cities().get(id).unwrap().hp < before);
            return;
        }
        if cmd == Command::EndTurn {
            break;
        }
        sim.execute(actor, cmd).unwrap();
    }
    panic!("no attack from {:?}", force(&npc, actor));
}

// The siege rally validates even brand-new recruits. The synthetic
// frontier army in setup is dispersed around the enemy, so move the
// land members into an actual assembly before expecting a lock.
fn stage_at_home(sim: &Simulator, actor: PlayerId, w: &mut WorldMut<'_>) {
    let s = sim.state();
    let p = s.players().get(actor).unwrap();
    let center = s.cities().get(p.capital).unwrap().plot;
    let b = s.board();
    let g = b.geometry();
    let mut stations = g
        .neighborhood(center, 2)
        .filter(|&q| b.is_passable_land(q) && !s.units().iter().any(|(_, u)| u.plot == q));
    for &id in &p.units {
        let u = s.units().get(id).unwrap();
        if sim.rules().unit(u.kind).domain == c6_rules::Domain::Land
            && g.distance(u.plot, center) > 2
        {
            w.move_unit(id, stations.next().unwrap());
        }
    }
}

#[test]
fn siege_requires_both_a_ranged_and_a_siege_role_and_counts_a_catapult_once() {
    let actor = PlayerId::new(3);
    let (mut npc, sim, id) = war(&duel(), actor);
    let siege = edit(&sim, |w| {
        w.set_turn(sim.state().turn() + 1);
        w.edit_city(id, |c| {
            c.outer_max_hp = 100;
            c.outer_hp = 100;
        });
    });
    let p = observe(&mut npc, &siege).proposal().unwrap();
    assert!(p.operation.siege());
    let mut early = npc.clone();
    allocate(&mut early, &siege, &[]);
    assert!(force(&early, actor).is_none_or(|f| !f.locked()));
    let id = siege.state().players().get(actor).unwrap().units[0];
    let siege = edit(&siege, |w| {
        w.edit_unit(id, |u| u.kind = siege.stock_ids().catapult);
        // The synthetic army was inserted outside the normal reveal pass.
        // Learn the frontier's foreign borders before projecting a rally.
        let mut rt = c6_sim::SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(siege.rules(), w, &mut rt);
    });
    let mut dispersed = npc.clone();
    allocate(&mut dispersed, &siege, &[]);
    assert_eq!(
        force(&dispersed, actor).unwrap().stage,
        AssaultStage::Assemble,
        "{:?}",
        force(&dispersed, actor)
    );
    let siege = edit(&siege, |w| stage_at_home(&siege, actor, w));
    allocate(&mut npc, &siege, &[]);
    let f = force(&npc, actor).unwrap();
    assert!(f.locked());
    assert_eq!(f.units.iter().filter(|&&member| member == id).count(), 1);
}

#[test]
fn interrupted_march_loses_its_orders_on_peace_and_expires_after_fifteen_turns() {
    let actor = PlayerId::new(2);
    let (mut npc, mut sim, _) = war(&duel(), actor);
    let mut rng = sim.state().rng().policy;
    for _ in 0..65 {
        let cmd = npc.choose_from_simulator(&sim, &mut rng);
        let deploying=force(&npc,actor).is_some_and(|f|matches!(&cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}|MovementOrder::MoveTo{unit,..}) if f.units.contains(unit)));
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(actor, cmd).unwrap();
        if deploying {
            break;
        }
    }
    let team = force(&npc, actor).unwrap();
    let peace = edit(&sim, |w| w.set_war(actor, ROME, false));
    let mut stopped = npc.clone();
    stopped.choose_from_simulator(&peace, &mut rng);
    assert!(force(&stopped, actor).is_none());
    // The opening planner uses full allowance even for a spent unit.
    // Keep every member beyond its forecast of the two-hex arrival ring.
    let first = sim.state().turn();
    let g = sim.state().board().geometry();
    for elapsed in [14, 15] {
        let later = edit(&sim, |w| {
            w.set_turn(first + elapsed);
            let stations = g.neighborhood(team.proposal.rally, 8).filter(|&q| {
                sim.state().board().is_passable_land(q)
                    && g.distance(q, team.proposal.plot) > 6
                    && !sim.state().units().iter().any(|(_, u)| u.plot == q)
            });
            for (&unit, to) in team.units.iter().zip(stations) {
                w.move_unit(unit, to);
                w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
            }
        });
        let mut delayed = npc.clone();
        for op in &mut delayed.state.seat_mut(actor).operations {
            if let NpcOperation::Assault(f) = op {
                f.stage = AssaultStage::March(first)
            }
        }
        observe(&mut delayed, &later);
        allocate(&mut delayed, &later, &[]);
        assert_eq!(force(&delayed, actor).is_some(), elapsed < 15);
    }
}

mod continuation;

#[test]
fn walled_duel_objective_requests_ram_then_locks_after_delivery_and_drops_on_loss() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, city) = war(&start, actor);
        let ids = sim.stock_ids();
        let units = &sim.state().players().get(actor).unwrap().units;
        let sim = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.player_mut(actor).unwrap().insert_tech(ids.masonry);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 100;
            });
            w.edit_unit(units[0], |u| u.kind = ids.archer);
        });
        assert!(
            observe(&mut npc, &sim)
                .proposal()
                .unwrap()
                .operation
                .siege()
        );
        allocate(&mut npc, &sim, &[]);
        let f = force(&npc, actor).unwrap();
        assert_eq!(f.stage, AssaultStage::Assemble);
        assert_eq!(
            npc.state().seats[actor.index()].development.assaults,
            [crate::npc::production::Request {
                slot: f.slot,
                kind: ids.battering_ram,
                bid: (f.proposal.value_q8 >> 8) * 256
            }]
        );
        let mut other = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(npc.state()).unwrap()).unwrap(),
        );
        let mut ram = UnitId::NONE;
        let delivery = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            stage_at_home(&sim, actor, w);
            let mut support = *w.state().units().get(units[1]).unwrap();
            support.kind = ids.battering_ram;
            ram = w.spawn_unit(support);
        });
        for driver in [&mut npc, &mut other] {
            observe(driver, &delivery);
            allocate(driver, &delivery, &[]);
            let f = force(driver, actor).unwrap();
            assert!(f.locked() && f.units.contains(&ram));
            assert!(
                driver.state().seats[actor.index()]
                    .development
                    .assaults
                    .is_empty()
            );
        }
        assert_eq!(npc.state(), other.state());
        let lost = edit(&delivery, |w| {
            w.set_turn(delivery.state().turn() + 1);
            w.transfer_city(city, QIN);
        });
        observe(&mut npc, &lost);
        allocate(&mut npc, &lost, &[]);
        assert!(force(&npc, actor).is_none());
    }
}

#[test]
fn nearby_active_assault_suppresses_only_the_unwounded_home_review() {
    let actor = PlayerId::new(3);
    let (mut npc, sim, _) = war(&duel(), actor);
    allocate(&mut npc, &sim, &[]);
    let mut assault = force(&npc, actor).unwrap().clone();
    let home = sim.state().players().get(actor).unwrap().capital;
    let p = sim.state().cities().get(home).unwrap().plot;
    let enemy = sim
        .state()
        .board()
        .geometry()
        .neighborhood(p, 2)
        .find(|&q| {
            q != p
                && sim.state().board().is_passable_land(q)
                && !sim.state().units().iter().any(|(_, u)| u.plot == q)
        })
        .unwrap();
    let sim = edit(&sim, |w| {
        let mut u = *sim.state().units().get(assault.units[0]).unwrap();
        u.owner = ROME;
        u.kind = sim.stock_ids().catapult;
        u.plot = enemy;
        w.spawn_unit(u);
        let mut rt = c6_sim::SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(sim.rules(), w, &mut rt);
    });
    let v = PlayerView::from_simulator(&sim, actor).unwrap();
    let mut reports = Vec::new();
    homeland::observe(&v, &mut reports, true);
    let mut reviews = homeland::Reviews::default();
    let c = v.own_city(home).unwrap();
    assert!(reviews.review(&v, c, &reports, &[]).priority().is_some());
    assault.proposal.plot = enemy;
    let ops = [NpcOperation::Assault(assault)];
    assert_eq!(reviews.review(&v, c, &reports, &ops).priority(), None);
    let wounded = edit(&sim, |w| w.edit_city(home, |c| c.hp -= 1));
    let v = PlayerView::from_simulator(&wounded, actor).unwrap();
    assert!(
        reviews
            .review(&v, v.own_city(home).unwrap(), &reports, &ops)
            .priority()
            .is_some()
    );
}

#[test]
fn offscreen_component_loss_between_orders_cancels_both_duel_minors_without_a_resurvey() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, id) = war(&start, actor);
        allocate(&mut npc, &sim, &[]);
        let site = force(&npc, actor).unwrap().proposal.plot;
        for retaken in [false, true] {
            let changed = edit(&sim, |w| {
                if retaken {
                    w.transfer_city(id, QIN);
                    w.transfer_city(id, ROME);
                } else {
                    w.remove_city(id);
                }
                w.update_player_sight(actor, |vis, _, _| {
                    vis.visible.remove(site.index());
                });
            });
            let mut copy = NpcDriver::from_state(
                bincode::deserialize(&bincode::serialize(npc.state()).unwrap()).unwrap(),
            );
            let v = PlayerView::from_simulator(&changed, actor).unwrap();
            assert!(!v.is_visible(site));
            let reports = observe(&mut copy, &changed);
            assert!(reports.reports.iter().all(|r| r.key.city != id));
            assert!(reports.proposal().is_none());
            assert!(!reports.connected(Key {
                city: id,
                owner: ROME
            }));
            copy.state.seat_mut(actor).check_assaults(&v);
            assert!(force(&copy, actor).is_none());
        }
    }
}

#[test]
fn siege_rally_counts_chains_and_requires_a_strict_majority_on_both_duel_seats() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = war(&start, actor);
        allocate(&mut npc, &sim, &[]);
        let mut f = force(&npc, actor).unwrap().clone();
        f.proposal.operation = AssaultType::Siege;
        f.units.truncate(4);
        let g = sim.state().board().geometry();
        let rally = f.proposal.rally;
        let pick = |from, radius, gap| {
            g.neighborhood(rally, radius)
                .find(|&p| g.distance(p, rally) == radius as u32 && g.distance(from, p) == gap)
                .unwrap()
        };
        let a = pick(rally, 2, 2);
        let b = pick(a, 4, 2);
        let c = pick(b, 6, 2);
        let far = pick(rally, 10, 10);
        let distant = g
            .neighbors_raw(far)
            .into_iter()
            .find(|p| p.is_some())
            .unwrap();
        for (third, expected) in [(distant, false), (c, true)] {
            let moved = edit(&sim, |w| {
                for (&id, p) in f.units.iter().zip([a, b, third, far]) {
                    w.move_unit(id, p);
                }
            });
            let v = PlayerView::from_simulator(&moved, actor).unwrap();
            assert_eq!(f.rallied(&v, 0), expected);
            f.proposal.operation = AssaultType::Early;
            assert!(f.rallied(&v, 0));
            let mut restored: AssaultForce =
                bincode::deserialize(&bincode::serialize(&f).unwrap()).unwrap();
            assert!(restored.rallied(&v, 4));
            f.proposal.operation = AssaultType::Siege;
        }
    }
}

mod discoveries;
