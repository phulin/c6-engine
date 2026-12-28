use super::*;
use crate::npc::{Activation, production::EconomicActivation, tactics::Progress};

fn open(npc: &mut NpcDriver, sim: &Simulator) {
    let actor = sim.state().active_player();
    let v = PlayerView::from_simulator(sim, actor).unwrap();
    let seat = npc.state.seat_mut(actor);
    seat.controllers.sync_cities(&v);
    seat.observe_refits(&v);
    seat.activation = Activation::new(v.turn());
    seat.activation.progress = Progress::Economy(EconomicActivation::Defense);
}

fn update(npc: &mut NpcDriver, sim: &mut Simulator) -> Vec<Command> {
    let actor = sim.state().active_player();
    let mut log = Vec::new();
    loop {
        let mut copy = resume(npc);
        let v = PlayerView::from_simulator(sim, actor).unwrap();
        let step = |n: &mut NpcDriver| {
            let seat = n.state.seat_mut(actor);
            seat.observe_refits(&v);
            seat.attack_cities(&v, &mut Default::default(), &mut Default::default())
        };
        let cmd = step(npc);
        assert_eq!(cmd, step(&mut copy));
        assert_eq!(npc.state(), copy.state());
        let Some(cmd) = cmd else { return log };
        log.push(cmd.clone());
        assert!(log.len() < 20);
        sim.execute(actor, cmd).unwrap();
    }
}

#[test]
fn blocked_return_keeps_its_controller_across_gains_until_the_levy_changes_ids() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (peace, _) = setup(&start, actor);
        let mut npc = NpcDriver::new();
        open(&mut npc, &peace);
        let v = PlayerView::from_simulator(&peace, actor).unwrap();
        let home = v.own_city(v.player().capital).unwrap().plot;
        let (unit, _) = v
            .owned_units()
            .filter(|(_, u)| u.kind == peace.stock_ids().warrior)
            .max_by_key(|(_, u)| v.distance(u.plot, home))
            .unwrap();
        let mut sim = edit(&peace, |w| {
            w.set_turn(v.turn() + 1);
            let mut p = w.player_mut(actor).unwrap();
            p.insert_tech(peace.stock_ids().archery);
            p.set_gold(0);
            drop(p);
            w.edit_unit(unit, |u| {
                u.kind = peace.stock_ids().slinger;
                u.hp = 90;
                u.movement = MovementPoints::from_whole(2);
            });
            let mut rt = c6_sim::SimRuntime::rebuild(w.state());
            c6_sim::visibility::refresh_all(peace.rules(), w, &mut rt);
        });
        open(&mut npc, &sim);
        let slot = npc.state.seat_mut(actor).controllers.refits[0];
        update(&mut npc, &mut sim);
        assert_eq!(
            npc.state.seat_mut(actor).controllers.refit_owner(unit),
            Some(slot)
        );
        let mut npc = resume(&npc);
        // An exhausted recruit retains its controller while another
        // priority-three tree starts and fails to find any free unit.
        let mut sim = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.player_mut(actor)
                .unwrap()
                .insert_civic(sim.stock_ids().c_craftsmanship);
            w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
        });
        open(&mut npc, &sim);
        assert_eq!(npc.state.seat_mut(actor).controllers.refits.len(), 2);
        assert!(update(&mut npc, &mut sim).is_empty());
        let seat = npc.state.seat_mut(actor);
        assert_eq!(seat.controllers.refits, [slot]);
        assert_eq!(seat.controllers.refitting, [(slot, unit)]);
        assert!(!seat.activation.available(unit));

        let mut sim = edit(&sim, |w| {
            w.set_active_player(QIN);
            w.add_envoys(QIN, actor, 5);
            w.player_mut(QIN).unwrap().set_gold(500_000);
            let mut rt = c6_sim::SimRuntime::rebuild(w.state());
            c6_sim::visibility::refresh_all(sim.rules(), w, &mut rt);
        });
        sim.execute(
            QIN,
            Command::Diplomacy(DiplomacyOrder::Levy { city_state: actor }),
        )
        .unwrap();
        assert!(sim.state().units().get(unit).is_none());
        let mut sim = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.set_active_player(actor);
        });
        let mut npc = resume(&npc);
        open(&mut npc, &sim);
        assert!(npc.state.seat_mut(actor).controllers.refitting.is_empty());
        assert!(update(&mut npc, &mut sim).is_empty());
        let seat = npc.state.seat_mut(actor);
        assert!(seat.controllers.refits.is_empty());
        assert_eq!(seat.controllers.create(), slot);
    }
}

#[test]
fn refit_detaches_the_second_linked_recruit_before_upgrading_in_slot_order() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (peace, _) = setup(&start, actor);
        let mut npc = NpcDriver::new();
        open(&mut npc, &peace);
        let v = PlayerView::from_simulator(&peace, actor).unwrap();
        let home = v.own_city(v.player().capital).unwrap().plot;
        let ids = peace.stock_ids();
        let mut pair = Vec::new();
        let mut sim = edit(&peace, |w| {
            w.set_turn(v.turn() + 1);
            let mut p = w.player_mut(actor).unwrap();
            p.insert_tech(ids.archery);
            p.insert_tech(ids.machinery);
            p.set_gold(0);
            drop(p);
            for (id, _) in v.owned_units().filter(|(_, u)| u.plot == home) {
                w.remove_unit(id);
            }
            for kind in [ids.slinger, ids.battering_ram] {
                let mut u = *v.owned_units().next().unwrap().1;
                u.kind = kind;
                u.hp = 100;
                u.plot = home;
                u.movement = MovementPoints::from_whole(2);
                pair.push(w.spawn_unit(u));
            }
            w.link_escort(pair[0], pair[1]);
            let mut rt = c6_sim::SimRuntime::rebuild(w.state());
            c6_sim::visibility::refresh_all(peace.rules(), w, &mut rt);
        });
        open(&mut npc, &sim);
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let order = v
            .units_in_slot_order()
            .filter_map(|(id, _)| pair.contains(&id).then_some(id))
            .collect::<Vec<_>>();
        assert_eq!(
            update(&mut npc, &mut sim),
            [
                Command::Movement(MovementOrder::BreakEscort { unit: order[1] }),
                Command::Unit(UnitOrder::Delete { unit: order[0] }),
                Command::Unit(UnitOrder::Delete { unit: order[1] })
            ]
        );
        assert!(npc.state.seat_mut(actor).controllers.refitting.is_empty());
    }
}

#[test]
fn refit_loans_follow_the_free_pool_and_require_a_positive_whole_bid() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = war(&start, actor);
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let seat = npc.state.seat_mut(actor);
        seat.activation = Activation::new(v.turn());
        let receiver = seat.schedule_assaults(&v)[0];
        let slot = seat.controllers.create();
        seat.controllers.refits.push(slot);
        let unit = v
            .units_in_slot_order()
            .find(|(_, u)| u.kind == sim.stock_ids().warrior)
            .unwrap()
            .0;
        seat.controllers.refitting.push((slot, unit));
        for (value, processed, loan) in
            [(255, false, false), (256, false, true), (256, true, false)]
        {
            let mut driver = resume(&npc);
            let seat = driver.state.seat_mut(actor);
            for op in &mut seat.operations {
                if let NpcOperation::Assault(f) = op {
                    f.proposal.value_q8 = value;
                }
            }
            seat.activation.done = v
                .units_in_slot_order()
                .filter_map(|(id, _)| (processed || id != unit).then_some(id))
                .collect();
            seat.muster(&v, receiver);
            assert_eq!(seat.controllers.refit_owner(unit).is_none(), loan);
            assert_eq!(
                force(&driver, actor).is_some_and(|f| f.units.contains(&unit)),
                loan
            );
        }
    }
}

#[test]
fn upgrade_successors_stay_processed_until_the_next_activation_after_reload() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (peace, _) = setup(&start, actor);
        let mut npc = NpcDriver::new();
        open(&mut npc, &peace);
        let v = PlayerView::from_simulator(&peace, actor).unwrap();
        let home = v.own_city(v.player().capital).unwrap().plot;
        let mut old = UnitId::NONE;
        let mut sim = edit(&peace, |w| {
            w.set_turn(v.turn() + 2);
            let mut p = w.player_mut(actor).unwrap();
            p.insert_tech(peace.stock_ids().archery);
            p.set_gold(50000);
            drop(p);
            for (id, _) in v.owned_units().filter(|(_, u)| u.plot == home) {
                w.remove_unit(id);
            }
            let mut u = *v.owned_units().next().unwrap().1;
            u.plot = home;
            u.kind = peace.stock_ids().slinger;
            u.movement = MovementPoints::from_whole(2);
            old = w.spawn_unit(u);
            let mut rt = c6_sim::SimRuntime::rebuild(w.state());
            c6_sim::visibility::refresh_all(peace.rules(), w, &mut rt);
        });
        let mut rng = sim.state().rng().policy;
        let mut log = Vec::new();
        loop {
            let cmd = npc.choose_from_simulator(&sim, &mut rng);
            assert_ne!(cmd, Command::EndTurn, "{log:?}");
            sim.execute(actor, cmd.clone()).unwrap();
            if cmd == (Command::Unit(UnitOrder::UpgradeUnit { unit: old })) {
                break;
            }
            log.push(cmd);
            assert!(log.len() < 30);
        }
        let id = sim
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.owner == actor && u.plot == home && u.kind == sim.stock_ids().archer)
            .unwrap()
            .0;
        let mut copy = resume(&npc);
        let mut seed = rng;
        assert_eq!(
            npc.choose_from_simulator(&sim, &mut rng),
            copy.choose_from_simulator(&sim, &mut seed)
        );
        assert_eq!(npc.state(), copy.state());
        assert!(!copy.state.seat_mut(actor).activation.available(id));
        let next = edit(&sim, |w| w.set_turn(sim.state().turn() + 1));
        open(&mut copy, &next);
        assert!(copy.state.seat_mut(actor).activation.available(id));
    }
}
