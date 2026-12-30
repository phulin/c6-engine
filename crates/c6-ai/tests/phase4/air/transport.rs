use super::*;
use c6_core::{ImprovementKind, UnitKind};
use c6_rules::{DistrictRole, training::Training};
use combat::CombatTarget;

fn spec_ops() -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.flags.paradrop)
        .unwrap()
        .kind
}

fn airport(w: &mut WorldMut<'_>, x: u32, pillaged: bool) {
    let r = stock_rules();
    let city = found(w, A, x);
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Aerodrome)
        .unwrap()
        .kind;
    let airport = r
        .buildings
        .iter()
        .find(|b| b.training == Some(Training::Airport))
        .unwrap()
        .kind;
    economy::complete_item(
        w,
        city,
        ProductionItem::District {
            kind,
            plot: plot(x + 1),
        },
    );
    w.add_city_building(city, airport);
    if pillaged {
        w.pillage_building(city, airport);
    }
}

#[test]
fn explicit_airport_center_and_picker_differ_and_every_passenger_finishes() {
    let (mut sim, (guard, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        airport(w, 3, false);
        airport(w, 14, false);
        found(w, B, 21);
        let guard = spawn(w, A, UnitKind::Horseman, 2);
        let builder = spawn(w, A, UnitKind::Builder, 2);
        w.link_escort(guard, builder);
        {
            w.set_unit_movement(builder, MovementPoints::from_whole(1));
            w.set_unit_has_moved(builder, true);
        };
        (guard, builder)
    });
    assert!(c6_sim::movement::airlift::Flight::Airlift.can_land(sim.world(), A, builder, plot(13)));
    assert!(!c6_sim::movement::airlift::Flight::Airlift.can_land(
        sim.world(),
        A,
        builder,
        plot(10)
    ));
    assert!(!c6_sim::movement::airlift::Flight::Airlift.can_land(
        sim.world(),
        B,
        builder,
        plot(13)
    ));
    let cmd = Command::Movement(MovementOrder::Airlift {
        unit: builder,
        to: plot(13),
    });
    let mut resumed = Simulator::from_snapshot(sim.snapshot());
    sim.execute(A, cmd.clone()).unwrap();
    resumed.execute(A, cmd).unwrap();
    for id in [guard, builder] {
        let passenger = sim.state().units().get(id).unwrap();
        assert_eq!(passenger.plot, plot(13));
        assert_eq!(passenger, resumed.state().units().get(id).unwrap());
        assert!(passenger.movement.is_zero() && passenger.has_moved && passenger.escort.is_some());
    }
}

#[test]
fn airlift_blocks_non_airports_pillaged_airports_and_occupied_formation_slots() {
    for case in 0..5 {
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            airport(w, 3, case == 0);
            airport(w, 14, case == 1);
            found(w, B, 21);
            let unit = spawn(w, A, UnitKind::Warrior, if case == 2 { 8 } else { 4 });
            w.set_improvement_by(plot(8), ImprovementKind::Airstrip, Some(A));
            if case == 3 {
                let partner = spawn(w, A, UnitKind::Builder, 4);
                w.link_escort(unit, partner);
                spawn(w, A, UnitKind::Builder, 15);
            }
            if case == 4 {
                spawn(w, B, UnitKind::Builder, 15);
            }
            unit
        });
        assert!(
            !c6_sim::movement::airlift::Flight::Airlift.can_land(sim.world(), A, unit, plot(15)),
            "case {case}"
        );
        assert!(
            sim.validate(
                A,
                &Command::Movement(MovementOrder::Airlift { unit, to: plot(15) })
            )
            .is_err()
        );
    }
}

#[test]
fn paradrop_rechecks_full_movement_control_visibility_and_friendly_range() {
    for case in 0..6 {
        let (mut sim, (unit, partner)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 21);
            let unit = spawn(w, A, spec_ops(), 3);
            let partner = spawn(w, A, UnitKind::Builder, 3);
            w.link_escort(unit, partner);
            if case != 1 {
                spawn(w, A, UnitKind::Warrior, 12);
            }
            if case == 2 {
                w.set_unit_movement(unit, MovementPoints::from_whole(2));
            }
            if case == 3 {
                w.set_war(A, B, true);
                spawn(w, B, UnitKind::Warrior, 4);
            }
            if case == 4 {
                w.set_terrain(plot(10), Terrain::Coast, false);
            }
            if case == 5 {
                spawn(w, A, UnitKind::Archer, 10);
            }
            (unit, partner)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let to = plot(10);
        assert_eq!(v.can_paradrop(unit, to), case == 0, "case {case}");
        assert_eq!(v.iter_paradrop_targets(unit).any(|p| p == to), case == 0);
        assert!(!v.can_paradrop(unit, plot(11)));
        assert!(!v.can_paradrop(partner, to));
        let cmd = Command::Movement(MovementOrder::Paradrop { unit, to });
        assert_eq!(sim.validate(A, &cmd).is_ok(), case == 0);
        if case == 0 {
            sim.execute(A, cmd).unwrap();
            let u = sim.state().units().get(unit).unwrap();
            assert_eq!(u.plot, to);
            assert!(u.escort.is_none() && u.movement.is_zero());
            let b = sim.state().units().get(partner).unwrap();
            assert_eq!(b.plot, plot(3));
            assert!(b.escort.is_none() && !b.movement.is_zero());
        }
    }
}

#[test]
fn neutral_airstrip_extends_drop_to_twelve_only_for_its_owner_while_operational() {
    for (owner, pillaged, ok) in [(A, false, true), (A, true, false), (B, false, false)] {
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 1);
            found(w, B, 22);
            w.set_improvement_by(plot(5), ImprovementKind::Airstrip, Some(owner));
            if pillaged {
                w.set_improvement_pillaged(plot(5), true);
            }
            spawn(w, A, UnitKind::Warrior, 17);
            spawn(w, A, spec_ops(), 6)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.can_paradrop(unit, plot(18)), ok);
        assert!(!v.can_paradrop(unit, plot(19)));
    }
}

#[test]
fn bypass_hits_support_not_the_escort_without_a_damage_draw_and_ends_movement() {
    for hp in [100, 40] {
        let (mut sim, (attacker, guard, ram)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.set_war(A, B, true);
            let attacker = spawn(w, A, spec_ops(), 6);
            w.set_unit_attacks_remaining(attacker, 2);
            let guard = spawn(w, B, UnitKind::Warrior, 8);
            let ram = spawn(w, B, UnitKind::BatteringRam, 8);
            w.set_unit_hp(ram, hp);
            w.link_escort(guard, ram);
            (attacker, guard, ram)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.visible_target(AttackMode::Ranged, plot(8)),
            Some(CombatTarget::Unit(guard))
        );
        let priority =
            c6_sim::combat::prepare_priority_target(sim.world(), A, attacker, plot(8)).unwrap();
        assert_eq!(priority.target, CombatTarget::Unit(ram));
        assert_eq!(
            c6_sim::combat::forecast_attack(sim.world(), priority).defender_damage,
            65
        );
        let before = sim.state().rng().gameplay;
        sim.execute(
            A,
            Command::Combat(CombatOrder::PriorityTarget {
                attacker,
                plot: plot(8),
            }),
        )
        .unwrap();
        let units = sim.state().units();
        assert_eq!(units.get(guard).unwrap().hp, 100);
        assert_eq!(units.get(ram).map(|u| u.hp), (hp > 65).then_some(hp - 65));
        assert_eq!(sim.state().rng().gameplay, before);
        let u = units.get(attacker).unwrap();
        assert!(u.movement.is_zero());
        assert_eq!(u.attacks_remaining, 1);
    }
}

#[test]
fn no_priority_attack_on_regular_civilian_combat_unit_district_or_unseen_site() {
    for case in 0..6 {
        let (sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, if case == 2 { 8 } else { 21 });
            w.set_war(A, B, true);
            spawn(
                w,
                B,
                match case {
                    0 => UnitKind::Builder,
                    1 => UnitKind::Warrior,
                    _ => UnitKind::BatteringRam,
                },
                8,
            );
            let id = spawn(
                w,
                A,
                if case == 3 {
                    UnitKind::Archer
                } else {
                    spec_ops()
                },
                if case == 4 { 4 } else { 6 },
            );
            if case == 5 {
                w.set_unit_attacks_remaining(id, 0);
            }
            id
        });
        assert!(
            sim.validate(
                A,
                &Command::Combat(CombatOrder::PriorityTarget {
                    attacker,
                    plot: plot(8)
                })
            )
            .is_err()
        );
    }
}

#[test]
fn aircraft_priority_command_uses_direct_weapon_instead_of_an_air_mission() {
    let r = stock_rules();
    for (kind, mode) in [
        (UnitKind::Fighter, AttackMode::Ranged),
        (UnitKind::Bomber, AttackMode::Bombard),
    ] {
        let (mut sim, (attacker, ram)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 21);
            w.set_war(A, B, true);
            let plane = train(w, city, kind);
            spawn(w, B, UnitKind::Warrior, 5);
            let ram = spawn(w, B, UnitKind::BatteringRam, 5);
            spawn(
                w,
                B,
                r.units.iter().find(|d| d.key == "mobile_sam").unwrap().kind,
                6,
            );
            (plane, ram)
        });
        let opt =
            c6_sim::combat::prepare_priority_target(sim.world(), A, attacker, plot(5)).unwrap();
        assert_eq!(opt.mode, mode);
        assert_eq!(opt.target, CombatTarget::Unit(ram));
        assert_eq!(
            c6_sim::combat::forecast_attack(sim.world(), opt).attacker_damage,
            0
        );
        sim.execute(
            A,
            Command::Combat(CombatOrder::PriorityTarget {
                attacker,
                plot: plot(5),
            }),
        )
        .unwrap();
        assert_eq!(sim.state().units().get(ram).unwrap().hp, 35);
        assert_eq!(sim.state().units().get(attacker).unwrap().hp, 100);
    }
}

#[test]
fn airlift_preserves_individual_recovery_and_paradrop_preserves_the_issuers() {
    let (mut game, (guard, builder, recon)) = scenario(&[PlayerKind::Major; 2], |w| {
        airport(w, 3, false);
        airport(w, 14, false);
        found(w, B, 21);
        let guard = spawn(w, A, UnitKind::Warrior, 2);
        let builder = spawn(w, A, UnitKind::Builder, 2);
        w.link_escort(guard, builder);
        let recon = spawn(w, A, spec_ops(), 3);
        spawn(w, A, UnitKind::Scout, 7);
        for id in [guard, builder, recon] {
            {
                w.set_unit_hp(id, 55);
                if id == builder {
                    w.set_unit_movement(id, MovementPoints::ONE);
                    w.set_unit_has_moved(id, true);
                    w.set_unit_acted(id, true);
                    w.set_unit_eligible_to_heal(id, false);
                }
            };
        }
        (guard, builder, recon)
    });
    game.execute(
        A,
        Command::Movement(MovementOrder::Airlift {
            unit: builder,
            to: plot(13),
        }),
    )
    .unwrap();
    game.execute(
        A,
        Command::Movement(MovementOrder::Paradrop {
            unit: recon,
            to: plot(6),
        }),
    )
    .unwrap();
    let mut game = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(game.state()).unwrap()).unwrap(),
    );
    let v = PlayerView::from_simulator(&game, A).unwrap();
    assert_eq!(
        v.own_unit(guard)
            .map(|u| c6_sim::movement::orders::recovery(game.world(), u)),
        Some(15)
    );
    assert_eq!(
        v.own_unit(builder)
            .map(|u| c6_sim::movement::orders::recovery(game.world(), u)),
        Some(0)
    );
    assert_eq!(
        v.own_unit(recon)
            .map(|u| c6_sim::movement::orders::recovery(game.world(), u)),
        Some(10)
    );
    game.execute(A, Command::ForceEndTurn).unwrap();
    crate::finish_recovery_round(&mut game);
    for (id, hp) in [(guard, 70), (builder, 55), (recon, 65)] {
        assert_eq!(game.state().units().get(id).unwrap().hp, hp);
    }
}
