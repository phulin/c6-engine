use super::*;

fn link(sim: &mut Simulator, guard: UnitId, charge: UnitId) {
    assert!(
        PlayerView::from_simulator(sim, A)
            .unwrap()
            .can_escort(guard, charge)
    );
    sim.execute(A, Command::Escort { guard, charge }).unwrap();
}
fn assert_group(sim: &Simulator, members: &[UnitId]) {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    let foreign = PlayerView::from_simulator(sim, B).unwrap();
    for &id in members {
        assert_eq!(
            view.formation_members(id).unwrap().collect::<Vec<_>>(),
            members
        );
        assert!(foreign.formation_members(id).is_none());
        assert_eq!(
            sim.state().units().get(id).unwrap().escort.is_none(),
            members.len() == 1
        );
    }
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
fn setup() -> (Simulator, [UnitId; 4]) {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 18);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(ids.shipbuilding.index());
        for x in 4..=10 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let jong = r
            .units
            .iter()
            .find(|d| d.key == "indonesian_jong")
            .unwrap()
            .kind;
        [ids.battering_ram, ids.warrior, ids.builder, jong].map(|kind| spawn(w, A, kind, 3))
    })
}
#[test]
fn four_classes_move_in_join_order_on_one_shared_budget_and_split_individually() {
    let (mut sim, [ram, soldier, builder, ship]) = setup();
    for (guard, charge) in [(ram, builder), (builder, ram), (soldier, soldier)] {
        assert!(sim.execute(A, Command::Escort { guard, charge }).is_err());
    }
    link(&mut sim, ship, builder);
    link(&mut sim, ram, ship);
    link(&mut sim, soldier, ram);
    let members = [ship, builder, ram, soldier];
    assert_group(&sim, &members);
    let state = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    for (i, id) in members.into_iter().enumerate() {
        let to = plot(4 + i as u32);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(!view.can_escort(id, ship));
        let step = view.spatial_queries().route(id, to).unwrap()[0];
        assert_eq!(step.remaining, MovementPoints::from_whole(4 - i as u32));
        assert_eq!(step.embarked, id != ship);
        sim.execute(A, Command::MoveUnit { unit: id, to }).unwrap();
        assert_eq!(sim.runtime().units_at(to).collect::<Vec<_>>(), members);
        assert_group(&sim, &members);
    }
    for (removed, rest) in [
        (ship, &members[1..]),
        (builder, &members[2..]),
        (ram, &members[3..]),
    ] {
        sim.execute(A, Command::BreakEscort { unit: removed })
            .unwrap();
        assert_group(&sim, &[removed]);
        assert_group(&sim, rest);
    }
    assert_eq!(
        sim.state().units().get(ship).unwrap().movement,
        MovementPoints::ONE
    );
    assert!(sim.state().units().get(soldier).unwrap().movement.is_zero());
}

#[test]
fn joining_an_existing_group_moves_only_the_acting_member_and_relinks_swapped_slots() {
    let (mut sim, [ram, soldier, builder, ship]) = setup();
    link(&mut sim, soldier, builder);
    link(&mut sim, ship, ram);
    link(&mut sim, builder, ship);
    assert_group(&sim, &[ship, ram, builder]);
    assert_group(&sim, &[soldier]);
    link(&mut sim, soldier, ship);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.remove_unit(ram);
    w.transfer_unit(builder, B);
    let sim = Simulator::from_snapshot(s);
    assert_group(&sim, &[ship, soldier]);
    assert!(sim.state().units().get(builder).unwrap().escort.is_none());
}

#[test]
fn promotion_preserves_membership_while_an_upgrade_detaches_only_its_recipient() {
    let ids = stock_rules().1;
    let (mut sim, [ram, soldier, builder, ship]) = setup();
    for id in [soldier, ram, builder] {
        link(&mut sim, ship, id);
    }
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new())
        .edit_unit(soldier, |u| u.xp = 15);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(
        A,
        Command::PromoteUnit {
            unit: soldier,
            promotion: ids.battlecry,
        },
    )
    .unwrap();
    assert_group(&sim, &[ship, soldier, ram, builder]);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.edit_unit(soldier, |u| u.movement = u.movement_start);
    {
        let mut p = w.player_mut(A).unwrap();
        p.gold = 50000;
        p.techs.insert(ids.iron_working.index());
        p.strategic_stock[ids.iron.index()] = 20;
    }
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(A, Command::UpgradeUnit { unit: soldier })
        .unwrap();
    assert_group(&sim, &[ship, ram, builder]);
    assert!(sim.state().units().get(soldier).is_none());
}

#[test]
fn cavalry_protects_its_entire_group_from_zone_of_control() {
    let ids = stock_rules().1;
    let (mut sim, [rider, ram, worker]) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        spawn(w, B, ids.warrior, 7);
        [ids.horseman, ids.battering_ram, ids.builder].map(|kind| spawn(w, A, kind, 5))
    });
    link(&mut sim, rider, ram);
    link(&mut sim, rider, worker);
    for id in [rider, ram, worker] {
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.spatial_queries().route(id, plot(6)).unwrap()[0].remaining,
            MovementPoints::ONE
        );
    }
    sim.execute(
        A,
        Command::MoveUnit {
            unit: worker,
            to: plot(6),
        },
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(ram).unwrap().movement,
        MovementPoints::ONE
    );
}
