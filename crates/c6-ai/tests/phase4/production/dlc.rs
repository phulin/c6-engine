use super::*;
use c6_core::UnitKind;
use c6_rules::{Channel, training::Training};
use c6_sim::MovementOrder;
use c6_sim::modifiers::unit_bonus;

#[test]
fn bermuda_moves_to_empty_deep_water_and_grants_currents_even_without_an_exit() {
    let r = stock_rules();
    for exit in [true, false] {
        let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 17);
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(r.ocean_tech.unwrap().index());
            w.set_terrain(plot(4), Terrain::Coast, false);
            w.set_terrain(plot(6), Terrain::Coast, false);
            w.set_terrain(plot(5), Terrain::Ocean, false);
            w.set_natural_wonder(plot(5), kind("Bermuda Triangle"));
            w.set_terrain(plot(15), Terrain::Ocean, false);
            w.set_feature(plot(15), Feature::Ice);
            w.set_terrain(plot(14), Terrain::Ocean, false);
            spawn(w, A, UnitKind::Galley, 14);
            if exit {
                w.set_terrain(plot(13), Terrain::Ocean, false);
            }
            spawn(w, A, UnitKind::Galley, 4)
        });
        let mut rt = SimRuntime::rebuild(sim.state());
        let path =
            |rt: &mut SimRuntime, p| movement::find_path(r, sim.state(), rt, u, p, false, 100);
        assert!(path(&mut rt, plot(5)).is_some());
        assert!(path(&mut rt, plot(6)).is_none());
        let calls = sim.state().rng().gameplay.call_count();
        let start = sim.state().units().get(u).unwrap().movement;
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: u,
                to: plot(5),
            }),
        )
        .unwrap();
        let s = sim.state();
        assert_eq!(s.rng().gameplay.call_count() - calls, u32::from(exit));
        assert_eq!(
            movement::max_movement(r, s, u),
            start + MovementPoints::from_whole(1)
        );
        let ship = s.units().get(u).unwrap();
        assert_eq!(ship.plot, plot(if exit { 13 } else { 5 }));
        assert_eq!(ship.movement, start - MovementPoints::from_whole(1));
        assert_eq!(unit_bonus(r, s, ship, Channel::MovementAllowance), 1);
        assert!(s.unit_grants(u).training.has(Training::MysteriousCurrents));
    }
}

#[test]
fn land_training_and_healing_survive_departure_and_ignore_civilians() {
    let r = stock_rules();
    for kind_id in [UnitKind::Warrior, UnitKind::Builder] {
        let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 17);
            w.set_natural_wonder(plot(4), kind("Giant's Causeway"));
            w.set_natural_wonder(plot(5), kind("Fountain of Youth"));
            spawn(w, A, kind_id, 6)
        });
        for x in [5, 6] {
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit {
                    unit: u,
                    to: plot(x),
                }),
            )
            .unwrap();
        }
        let s = sim.state();
        let eligible = i32::from(kind_id == UnitKind::Warrior);
        assert_eq!(s.unit_grants(u).training.strength(false), eligible * 5);
        assert_eq!(
            unit_bonus(r, s, s.units().get(u).unwrap(), Channel::Healing),
            eligible * 10
        );
    }
}

#[test]
fn lysefjord_grants_only_the_first_promotion_on_repeated_visits() {
    let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        w.set_natural_wonder(plot(4), kind("Lysefjord"));
        for x in [5, 6] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        spawn(w, A, UnitKind::Galley, 6)
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: u,
            to: plot(5),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(u).unwrap().can_promote());
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(u, |u| u.xp = 0);
    sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for x in [6, 5] {
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: u,
                to: plot(x),
            }),
        )
        .unwrap();
    }
    assert!(!sim.state().units().get(u).unwrap().can_promote());
}

#[test]
fn paititi_pays_the_origin_once_for_international_routes() {
    let r = stock_rules();
    let yields = |tiles, owner| {
        let (sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
            let a = found(w, A, 2);
            let b = found(w, owner, 9);
            for x in [1, 3].into_iter().take(tiles) {
                w.set_natural_wonder(plot(x), kind("Paititi"));
            }
            (a, b)
        });
        economy::trade::route_yields(r, sim.state(), a, b).gold
    };
    assert_eq!(yields(2, B), yields(0, B) + 400);
    assert_eq!(yields(2, A), yields(0, A));
}

#[test]
fn bermuda_uses_the_guard_to_validate_the_destination_and_moves_the_whole_formation_once() {
    let r = stock_rules();
    let (mut sim, (guard, charge, troop, ram)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        for t in [c6_core::TechKind::Shipbuilding, r.ocean_tech.unwrap()] {
            w.player_mut(A).unwrap().techs.insert(t.index());
        }
        w.set_terrain(plot(4), Terrain::Coast, false);
        for x in [5, 13, 14] {
            w.set_terrain(plot(x), Terrain::Ocean, false);
        }
        w.set_natural_wonder(plot(5), kind("Bermuda Triangle"));
        spawn(w, A, UnitKind::Galley, 14);
        let guard = spawn(w, A, UnitKind::Galley, 4);
        let charge = spawn(w, A, UnitKind::Builder, 4);
        w.edit_unit(charge, |u| u.embarked = true);
        w.link_escort(guard, charge);
        let troop = spawn(w, A, UnitKind::Warrior, 4);
        let ram = spawn(w, A, UnitKind::BatteringRam, 4);
        for member in [troop, ram] {
            w.edit_unit(member, |u| u.embarked = true);
            w.link_escort(guard, member);
        }
        (guard, charge, troop, ram)
    });
    let calls = sim.state().rng().gameplay.call_count();
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: ram,
            to: plot(5),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().rng().gameplay.call_count(), calls + 1);
    // The issuer is the ram. Appending to member zero does not start
    // that member until its own automation pass.
    assert_eq!(
        sim.state().units().get(guard).unwrap().standing_order,
        StandingOrder::Teleport
    );
    assert_eq!(sim.state().units().get(ram).unwrap().plot, plot(5));
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut replay = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
        .with_runtime_verification(true);
    for p in [A, B] {
        assert_eq!(
            sim.execute(p, Command::ForceEndTurn).unwrap(),
            replay.execute(p, Command::ForceEndTurn).unwrap()
        );
        assert_eq!(sim.state(), replay.state());
    }
    let s = sim.state();
    for id in [guard, charge, troop, ram] {
        let u = s.units().get(id).unwrap();
        assert_eq!(u.plot, plot(13));
        assert_eq!(u.embarked, id != guard);
        assert_eq!(
            s.unit_grants(id).training.has(Training::MysteriousCurrents),
            id == guard
        );
    }
}

#[test]
fn spent_entry_starts_teleport_before_hold_and_never_draws_a_second_exit() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(r.ocean_tech.unwrap().index());
        w.set_terrain(plot(4), Terrain::Coast, false);
        for x in [5, 13] {
            w.set_terrain(plot(x), Terrain::Ocean, false);
        }
        w.set_natural_wonder(plot(5), kind("Bermuda Triangle"));
        let ship = spawn(w, A, UnitKind::Galley, 4);
        w.edit_unit(ship, |u| u.movement = MovementPoints::ONE);
        ship
    });
    let calls = sim.state().rng().gameplay.call_count();
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveTo {
            unit,
            destination: plot(5),
        }),
    )
    .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(
        (u.plot, u.standing_order),
        (plot(13), StandingOrder::HeldTeleport)
    );
    assert_eq!(sim.state().rng().gameplay.call_count(), calls + 1);
    let mut replay = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    for actor in [A, B] {
        assert_eq!(
            sim.execute(actor, Command::ForceEndTurn).unwrap(),
            replay.execute(actor, Command::ForceEndTurn).unwrap()
        );
        assert_eq!(sim.state(), replay.state());
    }
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.plot, u.standing_order), (plot(13), StandingOrder::None));
}
