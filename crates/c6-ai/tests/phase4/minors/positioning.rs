use super::*;
use PlayerKind::*;
use c6_ai::NpcDriver;
use c6_core::UnitKind;
use c6_rules::MilitaryFormation;

const MINOR: &[PlayerKind] = &[Major, Major, CityState];

#[test]
fn support_chooses_intrinsic_strength_and_joins_an_existing_civilian_escort_on_arrival() {
    let (mut sim, (ram, guard, builder)) = scenario(MINOR, |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 5);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Warrior, 12);
        let guard = spawn(w, C, UnitKind::Warrior, 13);
        w.set_unit_formation(guard, MilitaryFormation::Corps);
        w.set_unit_hp(guard, 30);
        let builder = spawn(w, C, UnitKind::Builder, 13);
        w.link_escort(guard, builder);
        (spawn(w, C, UnitKind::BatteringRam, 12), guard, builder)
    });
    let mut ai = NpcDriver::new();
    let command = field::tactical(&mut sim, &mut ai);
    assert_eq!(
        command,
        Command::Movement(MovementOrder::MoveTo {
            unit: ram,
            destination: plot(13)
        })
    );
    sim.execute(C, command).unwrap();
    let mut resumed = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let mut copy = Simulator::from_snapshot(sim.snapshot());
    let link = npc_order(&sim, &mut ai);
    assert_eq!(link, npc_order(&copy, &mut resumed));
    assert_eq!(
        link,
        Command::Movement(MovementOrder::Escort { guard, charge: ram })
    );
    copy.execute(C, link).unwrap();
    let v = PlayerView::from_simulator(&copy, C).unwrap();
    let members = v.formation_members(guard).unwrap().collect::<Vec<_>>();
    assert_eq!(members.len(), 3);
    assert!(members.contains(&builder) && members.contains(&ram));
}

#[test]
fn support_uses_nearest_distant_partner_and_leaves_the_real_move_queued() {
    let (mut sim, ram) = scenario(MINOR, |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 5);
        w.set_active_player(C);
        let farther = spawn(w, C, UnitKind::Warrior, 8);
        w.set_unit_formation(farther, MilitaryFormation::Corps);
        spawn(w, C, UnitKind::Warrior, 9);
        spawn(w, C, UnitKind::BatteringRam, 15)
    });
    let command = field::tactical(&mut sim, &mut NpcDriver::new());
    assert_eq!(
        command,
        Command::Movement(MovementOrder::MoveTo {
            unit: ram,
            destination: plot(9)
        })
    );
    sim.execute(C, command).unwrap();
    assert!(
        matches!(sim.state().units().get(ram).unwrap().orders,UnitOrders { operation:Some(c6_sim::state::Operation::Active(c6_sim::state::UnitOperation::MoveTo{destination,..})), .. } if destination == plot(9))
    );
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
