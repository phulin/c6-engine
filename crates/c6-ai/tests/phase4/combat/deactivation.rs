//! XP2 tactical movement, stack relocation and destruction in local slot order.
use super::duel_promotions::duel;
use super::*;
use c6_ai::{MatchSnapshot, NpcDriver};
use c6_state::PlayerKind::{Barbarian, CityState, FreeCities, Major};
use c6_state::air::Base;

fn disperse() -> Command {
    Command::Movement(MovementOrder::DisperseStacks)
}
fn finish(unit: UnitId) -> Command {
    Command::Movement(MovementOrder::FinishMoves { unit })
}

fn replay_activation(sim: &mut Simulator) -> Vec<Command> {
    let actor = sim.state().active_player();
    let mut driver = NpcDriver::new();
    let mut rng = sim.state().rng().policy;
    let mut orders = Vec::new();
    for _ in 0..80 {
        let saved = MatchSnapshot {
            state: sim.snapshot(),
            policy_rng: rng,
            npc_ai: driver.state().clone(),
        };
        let restored: MatchSnapshot =
            bincode::deserialize(&bincode::serialize(&saved).unwrap()).unwrap();
        assert!(saved == restored);
        let mut branch = Simulator::from_snapshot(restored.state).with_runtime_verification(true);
        let mut copy = NpcDriver::from_state(restored.npc_ai);
        let mut stream = restored.policy_rng;
        let cmd = driver.choose_command(&PlayerView::from_simulator(sim, actor).unwrap(), &mut rng);
        assert_eq!(
            cmd,
            copy.choose_command(
                &PlayerView::from_simulator(&branch, actor).unwrap(),
                &mut stream
            )
        );
        assert_eq!(driver.state(), copy.state());
        assert_eq!(rng, stream);
        sim.validate(actor, &cmd).unwrap();
        if cmd == Command::EndTurn {
            return orders;
        }
        orders.push(cmd.clone());
        let events = sim.execute(actor, cmd.clone()).unwrap().events;
        assert_eq!(events, branch.execute(actor, cmd).unwrap().events);
        assert_eq!(sim.state(), branch.state());
    }
    panic!("uncompleted activation {orders:?}")
}

#[test]
fn duel_vacancy_takes_precedence_over_creation_order_and_preserves_guard_orders() {
    let i = stock_rules().1;
    let (mut sim, (actor, from, guard, partner, older)) = duel(|w, [from, _, _]| {
        let actor = w
            .state()
            .players()
            .iter()
            .find(|(_, p)| p.kind == Barbarian)
            .unwrap()
            .0;
        w.set_active_player(actor);
        let vacancy = spawn_at(w, actor, i.warrior, from);
        let older = spawn_at(w, actor, i.warrior, from);
        w.remove_unit(vacancy);
        let guard = spawn_at(w, actor, i.swordsman, from);
        let partner = spawn_at(w, actor, i.builder, from);
        w.link_escort(guard, partner);
        for uid in [older, guard, partner] {
            w.edit_unit(uid, |u| u.movement = MovementPoints::ZERO);
        }
        w.edit_unit(guard, |u| {
            u.standing_order = StandingOrder::Fortify;
            u.fortified_turns = 2;
        });
        (actor, from, guard, partner, older)
    });
    let orders = replay_activation(&mut sim);
    assert_eq!(orders.last(), Some(&disperse()));
    let us = sim.state().units();
    let moved = us.get(guard).unwrap();
    assert_ne!(moved.plot, from);
    assert_eq!(us.get(partner).unwrap().plot, moved.plot);
    assert_eq!(us.get(older).unwrap().plot, from);
    assert_eq!(moved.standing_order, StandingOrder::Fortify);
    assert_eq!(moved.fortified_turns, 0);
    assert!(!moved.has_moved);
    assert!(sim.validate(actor, &disperse()).is_err());
}

#[test]
fn stranded_carrier_and_ship_free_slots_in_reverse_order_while_aircraft_await_cleanup() {
    let i = stock_rules().1;
    let (mut sim, (carrier, plane, ship, last)) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 1);
        found(w, B, 21);
        w.set_active_player(C);
        w.set_terrain(plot(12), Terrain::Coast, false);
        let carrier = spawn(w, C, i.aircraft_carrier, 12);
        let plane = spawn(w, C, i.fighter, 12);
        w.base_aircraft(plane, Base::Carrier(carrier));
        w.edit_unit(carrier, |u| u.hp = 60);
        let ship = spawn(w, C, i.galley, 12);
        let last = spawn(w, C, i.builder, 15);
        (carrier, plane, ship, last)
    });
    assert!(
        !PlayerView::from_simulator(&sim, C)
            .unwrap()
            .can_delete(carrier)
    );
    let events = sim.execute(C, disperse()).unwrap().events;
    let deleted = events
        .iter()
        .filter_map(|e| {
            if let GameEvent::UnitDisbanded { unit, .. } = e {
                Some(*unit)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(deleted, [carrier, ship]);
    let mut s = sim.snapshot();
    assert!(s.flight(plane).is_none() && s.units().get(plane).is_none());
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [a, b, c] = [4, 6, 8].map(|x| spawn(&mut w, C, i.builder, x));
    assert_eq!(
        s.players()
            .get(C)
            .unwrap()
            .units_in_slot_order()
            .collect::<Vec<_>>(),
        [b, a, last, c]
    );
}

#[test]
fn stranded_captor_releases_the_civilian_without_deleting_it() {
    let i = stock_rules().1;
    let (mut sim, (guard, worker)) = scenario(&[Major, Major, Barbarian], |w| {
        found(w, A, 1);
        found(w, B, 21);
        w.set_active_player(C);
        for p in 0..192 {
            let p = PlotId::new(p);
            if p != plot(11) && w.state().board().geometry().distance(p, plot(11)) <= 4 {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        let guard = spawn(w, C, i.warrior, 11);
        let worker = spawn(w, C, i.builder, 11);
        w.record_capture(worker, A);
        w.record_barbarian_capture(worker, guard);
        w.link_escort(guard, worker);
        spawn(w, C, i.warrior, 11);
        (guard, worker)
    });
    sim.execute(C, disperse()).unwrap();
    let s = sim.state();
    assert!(s.units().get(guard).is_none());
    assert!(s.barbarian_captures().is_empty());
    assert!(s.units().get(worker).unwrap().escort.is_none());
    assert_eq!(s.captured_from(worker), Some(A));
}

#[test]
fn co_located_peaceful_aircraft_cause_dispersion_but_hostile_units_and_traders_do_not() {
    let i = stock_rules().1;
    for (other, war, expected) in [
        (i.fighter, false, true),
        (i.trader, false, false),
        (i.builder, false, true),
        (i.builder, true, false),
    ] {
        let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 9);
            w.set_active_player(C);
            w.set_war(A, C, war);
            spawn(w, A, other, 11);
            spawn(w, C, i.warrior, 11)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.needs_dispersion(), expected);
        assert_eq!(sim.validate(C, &disperse()).is_ok(), expected);
        if expected {
            sim.execute(C, disperse()).unwrap();
            assert_ne!(sim.state().units().get(unit).unwrap().plot, plot(11));
        }
    }
}

#[test]
fn safety_and_wander_filter_the_entire_formation_and_only_the_movers_layer() {
    let i = stock_rules().1;
    let (sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 9);
        w.set_active_player(C);
        w.set_war(B, C, true);
        let unit = spawn(w, C, i.warrior, 11);
        let worker = spawn(w, C, i.builder, 11);
        w.link_escort(unit, worker);
        spawn(w, C, i.builder, 12);
        spawn(w, A, i.battering_ram, 10);
        spawn(w, B, i.builder, 13);
        spawn(w, B, i.trader, 9);
        unit
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    for capture in [false, true] {
        assert!(!v.tactical_stop(unit, plot(12), capture));
        assert!(!v.tactical_stop(unit, plot(10), capture));
        assert_eq!(v.tactical_stop(unit, plot(13), capture), capture);
        assert!(v.tactical_stop(unit, plot(9), capture));
    }
}

#[test]
fn minor_wander_finishes_the_reserve_before_the_next_slot_reuses_its_origin() {
    let i = stock_rules().1;
    let (mut sim, (front, back)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        spawn(w, C, i.warrior, 10);
        let front = spawn(w, C, i.warrior, 12);
        let back = spawn(w, C, i.warrior, 11);
        for n in 0..192 {
            let p = PlotId::new(n);
            if ![plot(10), plot(11), plot(12), plot(13)].contains(&p)
                && w.state().board().geometry().distance(p, plot(11)) <= 3
            {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        (front, back)
    });
    let orders = replay_activation(&mut sim);
    let us = sim.state().units();
    for (unit, x) in [(front, 13), (back, 12)] {
        assert_eq!(us.get(unit).unwrap().plot, plot(x), "{orders:?}");
        assert!(us.get(unit).unwrap().movement.is_zero());
        assert_eq!(us.get(unit).unwrap().standing_order, StandingOrder::None);
        assert!(orders.contains(&finish(unit)), "{orders:?}");
    }
}

#[test]
fn finish_moves_validates_the_controller_and_preserves_activity_and_other_members() {
    let i = stock_rules().1;
    for kind in [Major, CityState, FreeCities, Barbarian] {
        let (mut sim, (unit, worker, foreign, trader)) = scenario(&[Major, Major, kind], |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 9);
            w.set_active_player(C);
            let unit = spawn(w, C, i.warrior, 11);
            let worker = spawn(w, C, i.builder, 11);
            w.link_escort(unit, worker);
            (
                unit,
                worker,
                spawn(w, A, i.builder, 2),
                spawn(w, C, i.trader, 8),
            )
        });
        assert!(sim.validate(C, &finish(foreign)).is_err());
        assert!(sim.validate(C, &finish(trader)).is_err());
        assert_eq!(sim.validate(C, &finish(unit)).is_ok(), kind != Major);
        if kind != Major {
            let before = *sim.state().units().get(worker).unwrap();
            sim.execute(C, finish(unit)).unwrap();
            assert_eq!(sim.state().units().get(worker), Some(&before));
            let u = sim.state().units().get(unit).unwrap();
            assert!(u.movement.is_zero() && !u.acted_this_turn && !u.has_moved);
            assert_eq!(u.standing_order, StandingOrder::None);
            assert!(sim.validate(C, &finish(unit)).is_err());
        }
    }
}

#[test]
fn mountain_barrier_triples_the_rank_of_a_nearer_revealed_alternative() {
    let i = stock_rules().1;
    let (mut sim, mover) = scenario(&[Major, Major, Barbarian], |w| {
        found(w, A, 1);
        found(w, B, 21);
        w.set_active_player(C);
        for p in 0..192 {
            let p = PlotId::new(p);
            if ![plot(8), plot(9), plot(10), plot(11), plot(13)].contains(&p)
                && w.state().board().geometry().distance(p, plot(11)) <= 5
            {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        spawn(w, C, i.warrior, 9);
        spawn(w, C, i.warrior, 10);
        let mover = spawn(w, C, i.warrior, 11);
        spawn(w, C, i.warrior, 11);
        w.update_player_sight(C, |s, _, _| {
            s.discovered.insert(plot(13).index());
        });
        mover
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.is_discovered(plot(13)) && v.is_discovered(plot(8)));
    sim.execute(C, disperse()).unwrap();
    assert_eq!(sim.state().units().get(mover).unwrap().plot, plot(8));
}

#[test]
fn a_later_member_resolves_the_new_conflict_in_formation_order() {
    let i = stock_rules().1;
    let (mut sim, (guard, worker, previous)) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 1);
        found(w, B, 21);
        w.set_active_player(C);
        let guard = spawn(w, C, i.warrior, 11);
        let worker = spawn(w, C, i.builder, 11);
        w.link_escort(guard, worker);
        spawn(w, C, i.warrior, 11);
        let previous = spawn(w, C, i.builder, 10);
        (guard, worker, previous)
    });
    let events = sim.execute(C, disperse()).unwrap().events;
    let moved = events
        .iter()
        .filter_map(|e| {
            if let GameEvent::UnitMoved { unit, from, to } = e {
                Some((*unit, *from, *to))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        moved,
        [
            (guard, plot(11), plot(10)),
            (worker, plot(11), plot(10)),
            (guard, plot(10), plot(9)),
            (worker, plot(10), plot(9))
        ]
    );
    assert_eq!(sim.state().units().get(previous).unwrap().plot, plot(10));
    assert!(sim.validate(C, &disperse()).is_err());
}

#[test]
fn a_wounded_barbarian_ship_uses_its_only_safe_exit_then_finishes_after_reload() {
    let i = stock_rules().1;
    let (mut sim, unit) = scenario(&[Major, Major, Barbarian], |w| {
        found(w, A, 1);
        found(w, B, 21);
        w.set_active_player(C);
        for x in [10, 11] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        spawn(w, A, i.archer, 8);
        let unit = spawn(w, C, i.galley, 10);
        w.edit_unit(unit, |u| u.hp = 90);
        unit
    });
    let orders = replay_activation(&mut sim);
    assert_eq!(
        orders,
        [
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) }),
            finish(unit)
        ]
    );
    let u = sim.state().units().get(unit).unwrap();
    assert!(u.movement.is_zero() && u.has_moved);
    assert_eq!(u.standing_order, StandingOrder::None);
}
