use super::*;
use PlayerKind::*;
use c6_ai::NpcDriver;
use c6_core::UnitKind;
use c6_rules::MilitaryFormation;

const MINOR: &[PlayerKind] = &[Major, Major, CityState];

#[test]
fn unassigned_rams_never_bid_for_a_nearby_or_distant_partner() {
    for x in [12, 15] {
        let (mut sim, ram) = scenario(MINOR, |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 5);
            w.set_active_player(C);
            let guard = spawn(w, C, UnitKind::Warrior, 13);
            w.set_unit_formation(guard, MilitaryFormation::Corps);
            let builder = spawn(w, C, UnitKind::Builder, 13);
            w.link_escort(guard, builder);
            spawn(w, C, UnitKind::BatteringRam, x)
        });
        let mut ai = NpcDriver::new();
        loop {
            let decision = ai.decide(&sim);
            if decision.command() == &Command::EndTurn {
                break;
            }
            sim.execute_decision(C, decision).unwrap();
            let u = sim.state().units().get(ram).unwrap();
            assert_eq!(u.plot, plot(x));
            assert!(u.escort.is_none());
            assert!(u.orders.operation.is_none());
        }
    }
}

#[test]
fn unassigned_settler_receives_a_land_escort_before_promotion() {
    let (mut sim, (guard, charge)) = scenario(MINOR, |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 5);
        w.set_active_player(C);
        let guard = spawn(w, C, UnitKind::Warrior, 13);
        w.set_unit_xp(guard, 15);
        (guard, spawn(w, C, UnitKind::Settler, 13))
    });
    let command = field::tactical(&mut sim, &mut NpcDriver::new());
    assert_eq!(
        command,
        Command::Movement(MovementOrder::Escort { guard, charge })
    );
    sim.execute(C, command).unwrap();
}

#[test]
fn chase_uses_last_reachable_map_target_and_fortifies_in_weapon_range() {
    for ranged in [false, true] {
        let (mut sim, unit) = scenario(BARBS, |w| {
            found(w, A, 1);
            found(w, B, 21);
            w.set_active_player(C);
            spawn(w, A, UnitKind::Warrior, 12);
            spawn(w, A, UnitKind::Warrior, 8);
            let unit = spawn(
                w,
                C,
                if ranged {
                    UnitKind::Archer
                } else {
                    UnitKind::Warrior
                },
                10,
            );
            w.set_unit_attacks_remaining(unit, 0);
            unit
        });
        let mut ai = NpcDriver::new();
        let command = npc_order(&sim, &mut ai);
        let expected = if ranged {
            MovementOrder::FortifyUnit { unit }
        } else {
            // The east neighbor is already in range for one movement
            // point. The two-step flank cannot precede it in PathCost order.
            MovementOrder::AttackMove {
                unit,
                destination: plot(11),
            }
        };
        assert_eq!(command, Command::Movement(expected));
        sim.execute(C, command).unwrap();
        if !sim.state().units().get(unit).unwrap().movement.is_zero() {
            let finish = npc_order(&sim, &mut ai);
            assert_eq!(
                finish,
                Command::Movement(MovementOrder::FinishMoves { unit })
            );
            sim.execute(C, finish).unwrap();
        }
        assert_eq!(npc_order(&sim, &mut ai), Command::EndTurn);
    }
}

#[test]
fn untargeted_escort_requires_one_friendly_formation() {
    for ambiguous in [false, true] {
        let (mut sim, (guard, civilian)) = scenario(MINOR, |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 5);
            w.set_active_player(C);
            let guard = spawn(w, C, UnitKind::Warrior, 13);
            let civilian = spawn(w, C, UnitKind::Settler, 13);
            if ambiguous {
                spawn(w, C, UnitKind::BatteringRam, 13);
            }
            (guard, civilian)
        });
        let command = Command::Movement(MovementOrder::Escort {
            guard,
            charge: c6_core::UnitId::NONE,
        });
        assert_eq!(sim.execute(C, command).is_ok(), !ambiguous);
        assert_eq!(
            sim.state()
                .escort_group(guard)
                .members()
                .any(|u| u == civilian),
            !ambiguous
        );
    }
}
