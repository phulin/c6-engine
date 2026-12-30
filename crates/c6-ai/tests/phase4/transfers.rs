use super::*;
use c6_sim::{MovementOrder, UnitOrder};

fn transfer(unit: UnitId, x: u32) -> Command {
    Command::Movement(MovementOrder::TransferToCity { unit, to: plot(x) })
}

fn targets(sim: &Simulator, unit: UnitId) -> Vec<PlotId> {
    let view =
        PlayerView::new(sim.rules(), sim.stock_ids(), sim.state(), sim.runtime(), A).unwrap();
    let visible: Vec<_> = view.iter_transfer_destinations(unit).collect();
    for x in 0..24 {
        assert_eq!(
            visible.contains(&plot(x)),
            sim.validate(A, &transfer(unit, x)).is_ok(),
            "x={x}"
        );
    }
    visible
}

#[test]
fn trader_changes_cities_across_a_divide_without_laying_roads_or_spending_capacity() {
    let ids = stock_rules().1;
    let (mut sim, trader) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, A, 15);
        found(w, B, 21);
        for i in 0..8 {
            w.set_terrain(PlotId::new(i * 24 + 9), Terrain::Mountain, false);
        }
        spawn(w, A, ids.trader, 15);
        spawn(w, A, ids.trader, 2)
    });
    assert_eq!(targets(&sim, trader), [plot(15)]);
    let cmd: Command =
        serde_json::from_slice(&serde_json::to_vec(&transfer(trader, 15)).unwrap()).unwrap();
    let result = sim.execute(A, cmd).unwrap();
    assert!(result.events.contains(&GameEvent::UnitMoved {
        unit: trader,
        from: plot(2),
        to: plot(15)
    }));
    let u = sim.state().units().get(trader).unwrap();
    assert!(u.movement.is_zero() && u.acted_this_turn && u.has_moved && !u.embarked);
    assert!(sim.state().trade_routes().is_empty());
    assert_eq!(sim.state().board().route(plot(3)), c6_core::RouteTier::None);
    assert!(targets(&sim, trader).is_empty());
    assert!(sim.runtime().units_at(plot(15)).any(|id| id == trader));
    assert!(!sim.runtime().units_at(plot(2)).any(|id| id == trader));
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .discovered
            .contains(plot(9).index())
    );
}

#[test]
fn foreign_origin_only_allows_traders_and_an_active_route_cannot_be_redirected() {
    let ids = stock_rules().1;
    let (mut sim, (trader, general)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 10);
        (
            spawn(w, A, ids.trader, 10),
            spawn(w, A, ids.great_general, 10),
        )
    });
    assert_eq!(targets(&sim, trader), [plot(2)]);
    assert!(targets(&sim, general).is_empty());
    sim.execute(A, transfer(trader, 2)).unwrap();

    let (mut sim, (unit, dest)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, A, 6);
        let dest = found(w, A, 10);
        found(w, B, 20);
        w.player_mut(A).unwrap().set_trade_capacity(1);
        (spawn(w, A, ids.trader, 2), dest)
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader: unit,
            destination: dest,
        }),
    )
    .unwrap();
    let before = sim.snapshot();
    assert!(targets(&sim, unit).is_empty());
    assert!(sim.execute(A, transfer(unit, 6)).is_err());
    assert_eq!(sim.state(), &before);
}

#[test]
fn transfer_breaks_escort_and_checks_domain_and_civilian_occupancy() {
    let ids = stock_rules().1;
    let (mut sim, (person, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, A, 8);
        found(w, A, 14);
        found(w, B, 20);
        let guard = spawn(w, A, ids.warrior, 2);
        let person = spawn(w, A, ids.great_general, 2);
        w.link_escort(guard, person);
        spawn(w, A, ids.builder, 8);
        w.set_terrain(plot(13), Terrain::Coast, false);
        spawn(w, A, ids.great_admiral, 14);
        spawn(w, A, ids.warrior, 14);
        spawn(w, A, ids.missionary, 14);
        (person, guard)
    });
    assert_eq!(targets(&sim, person), [plot(14)]);
    let before = sim.snapshot();
    assert!(sim.execute(A, transfer(person, 8)).is_err());
    assert!(
        sim.execute(
            A,
            Command::Movement(MovementOrder::TransferToCity {
                unit: person,
                to: PlotId::NONE
            })
        )
        .is_err()
    );
    assert_eq!(sim.state(), &before);
    let mp = sim.state().units().get(guard).unwrap().movement;
    sim.execute(A, transfer(person, 14)).unwrap();
    let guard = sim.state().units().get(guard).unwrap();
    assert_eq!(
        (guard.plot, guard.movement, guard.escort),
        (plot(2), mp, None)
    );
    let u = sim.state().units().get(person).unwrap();
    assert_eq!(
        (u.plot, u.escort, u.movement),
        (plot(14), None, MovementPoints::ZERO)
    );
}

#[test]
fn admiral_uses_coastal_centers_and_owned_sea_districts_but_must_depart_a_center() {
    let ids = stock_rules().1;
    let (mut sim, (admiral, land)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, A, 7);
        let coast = found(w, A, 13);
        found(w, B, 20);
        for x in [1, 12, 14] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.insert_district(c6_sim::state::District {
            id: c6_core::DistrictId::NONE,
            city: coast,
            plot: plot(12),
            kind: ids.harbor,
            completed: true,
            pillaged: false,
            hp: 0,
            max_hp: 0,
            outer_hp: 0,
            outer_max_hp: 0,
            construction_cost: 0,
            suspended_progress: 0,
            suspended_fraction: 0,
            repair_air_slots: 0,
            extra_regional_range: 0,
            extra_regional_production: 0,
            extra_regional_entertainment: 0,
            strikes_remaining: 0,
            last_damage_turn: None,
        });
        (
            spawn(w, A, ids.great_admiral, 2),
            spawn(w, A, ids.great_prophet, 2),
        )
    });
    assert_eq!(targets(&sim, admiral), [plot(13), plot(12)]);
    assert_eq!(targets(&sim, land), [plot(7), plot(13)]);
    sim.execute(A, transfer(admiral, 12)).unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(admiral, |u| u.movement = u.movement_start);
    assert!(targets(&Simulator::from_snapshot(state), admiral).is_empty());
}

#[test]
fn no_transfer_for_unrelated_units_or_unowned_commands() {
    let ids = stock_rules().1;
    let (sim, units) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, A, 8);
        found(w, B, 20);
        [
            spawn(w, A, ids.settler, 2),
            spawn(w, A, ids.builder, 2),
            spawn(w, A, ids.trader, 3),
            spawn(w, B, ids.trader, 20),
        ]
    });
    for unit in units {
        assert!(targets(&sim, unit).is_empty());
    }
}

#[test]
fn transferring_general_refreshes_the_guard_with_a_nearby_convoy() {
    let (r, i) = stock_rules();
    let (mut sim, (general, guard, convoy)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 5);
        found(w, A, 12);
        found(w, B, 20);
        w.set_terrain(plot(6), Terrain::Grassland, true);
        w.set_feature(plot(6), c6_rules::Feature::Woods);
        let guard = spawn(w, A, i.warrior, 5);
        let general = spawn(w, A, i.great_general, 5);
        let convoy = spawn(
            w,
            A,
            r.units
                .iter()
                .find(|d| d.key == "supply_convoy")
                .unwrap()
                .kind,
            3,
        );
        (general, guard, convoy)
    });
    let step = |unit, x| Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) });
    sim.execute(
        A,
        Command::Movement(MovementOrder::Escort {
            guard,
            charge: general,
        }),
    )
    .unwrap();
    sim.execute(A, step(convoy, 4)).unwrap();
    assert!(!sim.state().units().get(guard).unwrap().has_moved);
    sim.execute(A, transfer(general, 12)).unwrap();
    let mut sim = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    let u = sim.state().units().get(guard).unwrap();
    assert!(u.has_moved);
    assert_eq!(u.movement, MovementPoints::from_whole(2));
    assert!(sim.validate(A, &step(guard, 6)).is_err());
    sim.execute(A, step(convoy, 3)).unwrap();
    assert!(sim.validate(A, &step(guard, 6)).is_err());
}
