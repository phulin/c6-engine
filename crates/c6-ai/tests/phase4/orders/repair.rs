use super::*;
use crate::trade::setup;
use c6_core::UnitKind;
use c6_sim::state::air::Base;

fn hurt(w: &mut WorldMut<'_>, kind: UnitKind, x: u32) -> UnitId {
    let id = spawn(w, A, kind, x);
    w.edit_unit(id, |u| u.hp = 70);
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
        sim.world(),
        view(&sim).actor(),
        unit
    ));
    assert!(!c6_sim::movement::orders::can_rest_repair(
        sim.world(),
        B,
        unit
    ));
    issue(&mut sim, RestRepair { unit });
    let mut saved = restore(&sim);
    for hp in [70, 80, 90] {
        let u = view(&saved).own_unit(unit).unwrap();
        assert_eq!(
            (u.hp, u.fortified_turns, u.standing_order),
            (hp, 0, StandingOrder::RestRepair)
        );
        assert!(u.movement.is_zero() && !u.acted_this_turn && !u.has_moved);
        assert!(
            view(&saved).can_cancel(unit)
                && !c6_sim::movement::orders::can_wake(saved.state(), view(&saved).actor(), unit)
        );
        saved.execute(A, Command::EndTurn).unwrap();
        // Unit::SetDamage clears Heal only. RestRepair checks at activation.
        assert_eq!(
            view(&saved).own_unit(unit).unwrap().standing_order,
            StandingOrder::RestRepair
        );
        saved.execute(B, Command::EndTurn).unwrap();
    }
    assert_eq!(view(&saved).own_unit(unit).unwrap().hp, 100);
    assert!(
        c6_sim::movement::orders::ready_to_move(saved.state(), view(&saved).actor(), unit)
            && !c6_sim::movement::orders::can_rest_repair(
                saved.world(),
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
        w.edit_unit(unit, |u| {
            u.movement = MovementPoints::ZERO;
            u.acted_this_turn = true;
            u.eligible_to_heal = false;
        });
        (unit, guard)
    });
    assert!(!c6_sim::movement::orders::can_rest_repair(
        sim.world(),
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
    assert_eq!((u.hp, u.standing_order), (70, StandingOrder::RestRepair));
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
            w.edit_unit(unit, |u| u.embarked = true);
        }
        let ship = hurt(w, UnitKind::Galley, 7);
        let supplied = hurt(w, UnitKind::Galley, 8);
        let promotion = r
            .promotions
            .iter()
            .find(|p| p.key == "auxiliary_ships")
            .unwrap()
            .kind;
        w.edit_unit(supplied, |u| {
            u.promotions.insert(promotion.index());
        });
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
            c6_sim::movement::orders::can_rest_repair(sim.world(), view(&sim).actor(), unit),
            allowed,
            "{unit:?}"
        );
        assert_eq!(
            sim.execute(A, Command::Movement(RestRepair { unit }))
                .is_ok(),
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
                w.edit_player(A, |player| player.strategic_stock[resource.index()] = 20);
            }
            id
        });
        assert_eq!(
            c6_sim::movement::orders::can_rest_repair(sim.world(), view(&sim).actor(), unit),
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
        sim.world(),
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
        world.edit_player_facts(A, |player| {
            player.ages.age = c6_rules::Age::Dark;
            player
                .civics
                .insert(c6_core::CivicKind::PoliticalPhilosophy.index());
        });
        world.edit_player(A, |player| {
            player.set_government(c6_core::GovernmentKind::Oligarchy);
            let valor = r
                .policies
                .iter()
                .find(|d| d.key == "twilight_valor")
                .unwrap();
            player.active_policies_mut().push(valor.kind);
        });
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
        resumed.world(),
        view(&resumed).actor(),
        unit
    ));
}
