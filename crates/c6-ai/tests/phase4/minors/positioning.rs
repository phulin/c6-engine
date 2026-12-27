use super::*;
use PlayerKind::*;
use c6_ai::NpcDriver;
use c6_rules::MilitaryFormation;

const MINOR: &[PlayerKind] = &[Major, Major, CityState];

#[test]
fn support_chooses_intrinsic_strength_and_joins_an_existing_civilian_escort_on_arrival() {
    let ids = stock_rules().1;
    let (mut sim, (ram, guard, builder)) = scenario(MINOR, |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 5);
        w.set_active_player(C);
        spawn(w, C, ids.warrior, 12);
        let guard = spawn(w, C, ids.warrior, 13);
        w.edit_unit(guard, |u| {
            u.formation = MilitaryFormation::Corps;
            u.hp = 30;
        });
        let builder = spawn(w, C, ids.builder, 13);
        w.link_escort(guard, builder);
        (spawn(w, C, ids.battering_ram, 12), guard, builder)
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
    copy.runtime().verify_matches_rebuild(copy.state()).unwrap();
}

#[test]
fn support_uses_nearest_distant_partner_and_leaves_the_real_move_queued() {
    let ids = stock_rules().1;
    let (mut sim, ram) = scenario(MINOR, |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 5);
        w.set_active_player(C);
        let farther = spawn(w, C, ids.warrior, 8);
        w.edit_unit(farther, |u| u.formation = MilitaryFormation::Corps);
        spawn(w, C, ids.warrior, 9);
        spawn(w, C, ids.battering_ram, 15)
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
        matches!(sim.state().units().get(ram).unwrap().standing_order,StandingOrder::MoveTo{destination,..} if destination == plot(9))
    );
}

#[test]
fn unassigned_settler_receives_a_land_escort_before_promotion() {
    let ids = stock_rules().1;
    let (mut sim, (guard, charge)) = scenario(MINOR, |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 5);
        w.set_active_player(C);
        let guard = spawn(w, C, ids.warrior, 13);
        w.edit_unit(guard, |u| u.xp = 15);
        (guard, spawn(w, C, ids.settler, 13))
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
    let ids = stock_rules().1;
    for ranged in [false, true] {
        let (mut sim, unit) = scenario(BARBS, |w| {
            found(w, A, 1);
            found(w, B, 21);
            w.set_active_player(C);
            spawn(w, A, ids.warrior, 12);
            spawn(w, A, ids.warrior, 8);
            let unit = spawn(w, C, if ranged { ids.archer } else { ids.warrior }, 10);
            w.edit_unit(unit, |u| u.attacks_remaining = 0);
            unit
        });
        let mut ai = NpcDriver::new();
        let command = npc_order(&sim, &mut ai);
        let expected = if ranged {
            MovementOrder::FortifyUnit { unit }
        } else {
            // The first open reachable space can be off-axis. Pick by
            // planner order rather than assuming a straight-line advance.
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            let destination = v
                .spatial_queries()
                .reach(unit, 1)
                .iter()
                .find(|a| a.can_stop && v.distance(a.plot, plot(12)) == 1)
                .unwrap()
                .plot;
            assert!(v.distance(destination, plot(8)) > 1);
            MovementOrder::AttackMove { unit, destination }
        };
        assert_eq!(command, Command::Movement(expected));
        sim.execute(C, command).unwrap();
        assert_eq!(npc_order(&sim, &mut ai), Command::EndTurn);
    }
}
