use super::*;
use MovementOrder::*;
use c6_core::UnitKind;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn replay(sim: &mut Simulator, order: MovementOrder) {
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut copy = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
        .with_runtime_verification(true);
    let cmd = Command::Movement(order);
    sim.validate(A, &cmd).unwrap();
    assert_eq!(
        sim.execute(A, cmd.clone()).unwrap(),
        copy.execute(A, cmd).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn disembarking_through_a_friendly_stack_prices_the_path_but_debits_each_placement() {
    for linked in [false, true] {
        let (mut sim, p, (guard, worker)) = duel(|w, p| {
            let settler = spawn_at(w, A, UnitKind::Settler, p.beach);
            lifecycle::apply_found_city(w, A, settler, p.beach, "Rome".into());
            spawn_at(w, A, UnitKind::Warrior, p.beach);
            for plot in [p.inland, p.beach] {
                w.set_route(plot, c6_core::RouteTier::Railroad);
            }
            let guard = spawn_at(w, A, UnitKind::Warrior, p.sea);
            let worker = linked.then(|| spawn_at(w, A, UnitKind::Builder, p.sea));
            for unit in std::iter::once(guard).chain(worker) {
                w.edit_unit(unit, |u| {
                    u.embarked = true;
                    u.movement = Mp::from_whole(4);
                    u.movement_start = u.movement;
                });
            }
            (guard, worker)
        });
        if let Some(charge) = worker {
            replay(&mut sim, Escort { guard, charge });
        }
        let mut q = view(&sim).spatial_queries();
        let route = q.route(guard, p.inland).unwrap();
        assert_eq!(route[0].plot, p.beach);
        assert!(!route[0].can_stop);
        assert_eq!(route[0].exit_cost, Mp::from_whole(2));
        assert_eq!(route[1].remaining, Mp::THREE_QUARTERS);
        assert_eq!(route[1].unit_remaining, Some(Mp::THREE_QUARTERS));
        replay(
            &mut sim,
            MoveVia {
                unit: guard,
                via: vec![p.beach],
                destination: p.inland,
            },
        );
        for unit in std::iter::once(guard).chain(worker) {
            let u = sim.state().units().get(unit).unwrap();
            assert_eq!(
                (u.plot, u.movement, u.embarked),
                (p.inland, Mp::THREE_QUARTERS, false)
            );
        }
    }
}

#[test]
fn embarkation_prices_the_departure_domain_and_locks_in_the_arrival_domain() {
    for landing in [false, true] {
        let (mut sim, p, unit) = duel(|w, p| {
            let settler = spawn_at(w, A, UnitKind::Settler, p.beach);
            lifecycle::apply_found_city(w, A, settler, p.beach, "Rome".into());
            let unit = spawn_at(
                w,
                A,
                UnitKind::Builder,
                if landing { p.sea } else { p.beach },
            );
            w.edit_unit(unit, |u| u.embarked = landing);
            let guard = if landing {
                p.bay
            } else {
                let g = w.state().board().geometry();
                let guard = g
                    .neighbors_raw(p.sea)
                    .into_iter()
                    .find(|&q| q.is_some() && g.is_adjacent(q, p.beach))
                    .unwrap();
                w.set_terrain(guard, Terrain::Coast, false);
                w.set_feature(guard, Feature::None);
                guard
            };
            spawn_at(w, B, UnitKind::Galley, guard);
            unit
        });
        let to = if landing { p.beach } else { p.sea };
        let mut q = view(&sim).spatial_queries();
        let path = q.ordered(unit, to, MovePolicy::MOVE).unwrap();
        assert_eq!(path[0].remaining.is_zero(), landing);
        let at = q.reach(unit, 1).iter().find(|a| a.plot == to).unwrap();
        assert_eq!(at.remaining, Mp::ZERO);
        assert_eq!(
            at.unit_remaining,
            Some(if landing { Mp::ZERO } else { Mp::ONE })
        );
        replay(&mut sim, MoveUnit { unit, to });
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!((u.embarked, u.moved_into_zoc), (!landing, !landing));
        assert_eq!(u.movement.is_zero(), landing);
    }
}
