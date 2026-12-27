use super::*;
use c6_ai::{NpcDriver, npc::NpcOperation};

fn restore(npc: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(npc.state()).unwrap()).unwrap())
}

#[test]
fn occupied_ram_meeting_swaps_the_blocker_then_rechecks_both_orders() {
    let ids = stock_rules().1;
    let (mut sim, (city, ram, guard, blocker)) = scenario(BARBS, |w| {
        let city = found(w, A, 2);
        found(w, B, 22);
        w.set_active_player(C);
        let ram = spawn(w, C, ids.battering_ram, 12);
        let guard = spawn(w, C, ids.warrior, 13);
        let blocker = spawn(w, C, ids.archer, 12);
        (city, ram, guard, blocker)
    });
    attach_expedition(&mut sim, city, plot(2), vec![ram, guard, blocker], true);
    let mut ai = NpcDriver::new();
    let swap = npc_order(&sim, &mut ai);
    assert_eq!(
        swap,
        Command::Movement(MovementOrder::SwapUnits {
            first: guard,
            second: blocker
        })
    );
    sim.execute(C, swap).unwrap();
    assert_eq!(sim.state().units().get(blocker).unwrap().plot, plot(13));
    let mut replay = restore(&ai);
    let mut lost = restore(&ai);
    let mut state = sim.snapshot();
    state.world_mut(&mut DeltaLog::new()).remove_unit(ram);
    let interrupted = Simulator::from_snapshot(state);
    let next = npc_order(&interrupted, &mut lost);
    assert!(!matches!(next,Command::Movement(MovementOrder::Escort{charge,..}) if charge==ram));
    interrupted.validate(C, &next).unwrap();
    let link = npc_order(&sim, &mut ai);
    assert_eq!(link, npc_order(&sim, &mut replay));
    assert_eq!(
        link,
        Command::Movement(MovementOrder::Escort { guard, charge: ram })
    );
    sim.execute(C, link).unwrap();
    assert_eq!(ai.state(), replay.state());
}

#[test]
fn independent_advance_uses_the_furthest_member_and_abandons_a_transferred_target() {
    let ids = stock_rules().1;
    let (mut sim, (home, target)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::FreeCities],
        |w| {
            let target = found(w, A, 2);
            found(w, B, 22);
            let home = found(w, C, 14);
            w.set_active_player(C);
            let mut free = c6_state::entities::FreeCity::default();
            for x in [12, 8] {
                free.roster.push(spawn(w, C, ids.warrior, x));
            }
            w.edit_city(home, |c| c.identity.independent = Some(Box::new(free)));
            w.record_aggressor(plot(14), A);
            (home, target)
        },
    );
    let mut ai = NpcDriver::new();
    for _ in 0..3 {
        let cmd = npc_order(&sim, &mut ai);
        let launched =
            matches!(cmd,Command::Raid(RaidOrder::MobilizeFreeCity{city,..}) if city==home);
        sim.execute(C, cmd).unwrap();
        if launched {
            break;
        }
    }
    let rally = |npc: &NpcDriver| {
        npc.state().seats[C.index()]
            .operations
            .iter()
            .find_map(|op| match op {
                NpcOperation::FreeCityAssault { rally, .. } => Some(*rally),
                _ => None,
            })
    };
    assert_eq!(rally(&ai), Some(plot(8)));
    let mut replay = restore(&ai);
    let mut interrupted = restore(&ai);
    let next = npc_order(&sim, &mut ai);
    assert_eq!(next, npc_order(&sim, &mut replay));
    sim.validate(C, &next).unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .transfer_city(target, B);
    let sim = Simulator::from_snapshot(state);
    let next = npc_order(&sim, &mut interrupted);
    sim.validate(C, &next).unwrap();
    assert_eq!(rally(&interrupted), None);
}
