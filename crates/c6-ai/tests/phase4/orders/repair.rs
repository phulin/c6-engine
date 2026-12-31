use super::*;
use crate::trade::setup;
use c6_core::UnitKind;
use c6_sim::state::air::Base;

fn hurt(w: &mut WorldMut<'_>, kind: UnitKind, x: u32) -> UnitId {
    let id = spawn(w, A, kind, x);
    w.set_unit_hp(id, 70);
    id
}

#[test]
fn rest_repair_spends_movement_without_acting_or_fortifying_and_wakes_at_turn_start() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 2);
        spawn(w, B, UnitKind::Settler, 18);
        hurt(w, UnitKind::Builder, 8)
    });
    assert!(c6_sim::movement::orders::can_rest_repair(
        sim.state(),
        view(&sim).actor(),
        unit
    ));
    assert!(!c6_sim::movement::orders::can_rest_repair(
        sim.state(),
        B,
        unit
    ));
    issue(&mut sim, RestRepair { unit });
    let mut saved = restore(&sim);
    for hp in [70, 80, 90] {
        let u = view(&saved).own_unit(unit).unwrap();
        assert_eq!(
            (u.hp, u.fortified_turns, u.orders),
            (
                hp,
                0,
                UnitOrders::active(c6_sim::state::UnitOperation::RestRepair)
            )
        );
        assert!(u.movement.is_zero() && !u.acted_this_turn && !u.has_moved);
        assert!(
            view(&saved).can_cancel(unit)
                && !c6_sim::movement::orders::can_wake(saved.state(), view(&saved).actor(), unit)
        );
        saved.execute(A, Command::EndTurn).unwrap();
        // Unit::SetDamage clears Heal only. RestRepair checks at activation.
        assert_eq!(
            view(&saved).own_unit(unit).unwrap().orders,
            UnitOrders::active(c6_sim::state::UnitOperation::RestRepair)
        );
        saved.execute(B, Command::EndTurn).unwrap();
    }
    assert_eq!(view(&saved).own_unit(unit).unwrap().hp, 100);
    assert!(
        c6_sim::movement::orders::ready_to_move(saved.state(), view(&saved).actor(), unit)
            && !c6_sim::movement::orders::can_rest_repair(
                saved.state(),
                view(&saved).actor(),
                unit
            )
    );
    issue(&mut sim, Cancel { unit });
    assert!(view(&sim).own_unit(unit).unwrap().movement.is_zero());
    next(&mut sim);
    assert!(c6_sim::movement::orders::ready_to_move(
        sim.state(),
        view(&sim).actor(),
        unit
    ));
}

#[test]
fn held_repair_does_not_undo_an_action_and_only_spends_its_own_moves() {
    let (mut sim, (unit, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 2);
        spawn(w, B, UnitKind::Settler, 18);
        let unit = hurt(w, UnitKind::Builder, 8);
        let guard = hurt(w, UnitKind::Warrior, 8);
        w.link_escort(guard, unit);
        w.set_unit_movement(unit, MovementPoints::ZERO);
        w.set_unit_acted(unit, true);
        w.set_unit_eligible_to_heal(unit, false);
        (unit, guard)
    });
    assert!(!c6_sim::movement::orders::can_rest_repair(
        sim.state(),
        view(&sim).actor(),
        guard
    ));
    issue(&mut sim, RestRepair { unit });
    assert!(
        c6_sim::movement::orders::can_wake(sim.state(), view(&sim).actor(), unit)
            && view(&sim).can_cancel(unit)
    );
    next(&mut sim);
    let u = view(&sim).own_unit(unit).unwrap();
    assert_eq!(
        (u.hp, u.orders),
        (
            70,
            UnitOrders::active(c6_sim::state::UnitOperation::RestRepair)
        )
    );
    assert!(u.movement.is_zero());
    assert!(!view(&sim).own_unit(guard).unwrap().movement.is_zero());
    assert!(!c6_sim::movement::orders::ready_to_move(
        sim.state(),
        view(&sim).actor(),
        guard
    ));
}

#[test]
fn rest_repair_requires_positive_domain_rate_and_respects_religious_healing() {
    let r = stock_rules();
    let (mut sim, units) = scenario(&[PlayerKind::Major; 2], |w| {
        setup(w, 18);
        let monastery = r
            .improvements
            .iter()
            .find(|d| d.city_state == Some(c6_rules::CityState::Armagh))
            .unwrap()
            .kind;
        w.set_improvement(plot(1), monastery);
        let religious = hurt(w, UnitKind::Missionary, 1);
        let outside = hurt(w, UnitKind::Missionary, 10);
        for x in [3, 5, 7, 8] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let home = hurt(w, UnitKind::Warrior, 3);
        let away = hurt(w, UnitKind::Warrior, 5);
        for unit in [home, away] {
            w.set_unit_embarked(unit, true);
        }
        let ship = hurt(w, UnitKind::Galley, 7);
        let supplied = hurt(w, UnitKind::Galley, 8);
        let promotion = r
            .promotions
            .iter()
            .find(|p| p.key == "auxiliary_ships")
            .unwrap()
            .kind;
        w.grant_unit_promotion(supplied, promotion.index());
        let great = hurt(w, r.units.iter().find(|d| d.great_person).unwrap().kind, 12);
        [
            (religious, true, 85),
            (outside, false, 70),
            (home, true, 85),
            (away, false, 70),
            (ship, false, 70),
            (supplied, true, 80),
            (great, false, 80),
        ]
    });
    for (unit, allowed, _) in units {
        assert_eq!(
            c6_sim::movement::orders::can_rest_repair(sim.state(), view(&sim).actor(), unit),
            allowed,
            "{unit:?}"
        );
        assert_eq!(
            sim.submit_operation(A, Command::Movement(RestRepair { unit }))
                .unwrap(),
            allowed
        );
    }
    sim.execute(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut sim);
    for (unit, _, hp) in units {
        assert_eq!(view(&sim).own_unit(unit).unwrap().hp, hp, "{unit:?}");
    }
}

#[test]
fn aircraft_repair_requires_access_to_a_strategic_resource() {
    let r = stock_rules();
    for access in [false, true] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            let (city, _, _) = setup(w, 18);
            let id = hurt(w, UnitKind::Fighter, 2);
            w.base_aircraft(id, Base::Center(city));
            if access {
                let resource = r.unit(UnitKind::Fighter).prereq_resource.unwrap();
                w.set_strategic_stock(A, resource, 20);
            }
            id
        });
        assert_eq!(
            c6_sim::movement::orders::can_rest_repair(sim.state(), view(&sim).actor(), unit),
            access
        );
        if access {
            issue(&mut sim, RestRepair { unit });
        }
        sim.execute(A, Command::EndTurn).unwrap();
        crate::finish_recovery_round(&mut sim);
        assert_eq!(
            view(&sim).own_unit(unit).unwrap().hp,
            if access { 90 } else { 70 }
        );
    }
}

#[test]
fn waiting_units_cannot_repair_and_territory_policy_wakes_active_repair_at_turn_start() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 2);
        spawn(w, B, UnitKind::Settler, 18);
        hurt(w, UnitKind::Builder, 8)
    });
    issue(&mut sim, Sleep { unit });
    assert!(!c6_sim::movement::orders::can_rest_repair(
        sim.state(),
        view(&sim).actor(),
        unit
    ));
    issue(&mut sim, Wake { unit });
    issue(&mut sim, RestRepair { unit });
    let mut snapshot = sim.snapshot();
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut world = snapshot.world_mut(&mut context);
        world.set_world_era(c6_rules::Era::Classical);
        world.set_age(A, c6_rules::Age::Dark);
        world.grant_civic(A, c6_core::CivicKind::PoliticalPhilosophy);
        {
            world.set_government(A, c6_core::GovernmentKind::Oligarchy);
            let valor = r
                .policies
                .iter()
                .find(|d| d.key == "twilight_valor")
                .unwrap();
            world.add_active_policy(A, valor.kind);
        };
    }
    let mut resumed = Simulator::from_snapshot(snapshot);
    next(&mut resumed);
    assert!(c6_sim::movement::orders::ready_to_move(
        resumed.state(),
        view(&resumed).actor(),
        unit
    ));
    assert_eq!(view(&resumed).own_unit(unit).unwrap().hp, 70);
    assert!(!c6_sim::movement::orders::can_rest_repair(
        resumed.state(),
        view(&resumed).actor(),
        unit
    ));
}
