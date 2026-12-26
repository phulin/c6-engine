use super::*;
use c6_sim::diplomacy::levy;

#[test]
fn levy_preserves_ids_and_returns_survivors_after_thirty_turns_or_lost_suzerainty() {
    let ids = stock_rules().1;
    let (mut sim, (warrior, archer, builder)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            for (id, x) in [(A, 2), (B, 10), (C, 19)] {
                found(w, id, x);
            }
            w.set_met(A, C);
            w.add_envoys(A, C, 3);
            w.player_mut(A).unwrap().gold = 20000;
            (
                spawn(w, C, ids.warrior, 18),
                spawn(w, C, ids.archer, 17),
                spawn(w, C, ids.builder, 20),
            )
        },
    );
    let price = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .levy_cost(C)
        .unwrap();
    assert_eq!(
        PlayerView::from_simulator(&sim, B).unwrap().levy_cost(C),
        None
    );
    assert_eq!(
        price,
        100 * i64::from(sim.rules().unit(ids.warrior).cost + sim.rules().unit(ids.archer).cost)
    );
    sim.execute(A, Command::Levy { city_state: C }).unwrap();
    assert!(sim.execute(A, Command::Levy { city_state: C }).is_err());
    assert_eq!(sim.state().players().get(A).unwrap().gold, 20000 - price);
    assert_eq!(sim.state().units().get(warrior).unwrap().owner, A);
    assert_eq!(sim.state().units().get(builder).unwrap().owner, C);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    for mode in 0..3 {
        let mut state: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let turn = state.turn();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.remove_unit(archer);
        w.set_turn(turn + 29);
        levy::settle(&mut w);
        assert_eq!(w.state().units().get(warrior).unwrap().owner, A);
        match mode {
            0 => w.set_turn(turn + 30),
            1 => w.add_envoys(B, C, 3),
            _ => w.set_war(A, C, true),
        }
        levy::settle(&mut w);
        assert_eq!(state.units().get(warrior).unwrap().owner, C);
        assert!(state.units().get(archer).is_none());
        assert!(state.diplomacy().levies().is_empty());
    }
}

#[test]
fn barbarian_report_must_reach_home_before_guard_raids() {
    use c6_ai::{NpcDriver, npc::NpcOperation::*};
    use c6_core::Rng;
    let ids = stock_rules().1;
    let (sim, (guard, scout, city)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
        |w| {
            let city = found(w, A, 3);
            found(w, B, 21);
            w.place_camp(plot(11), 1);
            (
                spawn(w, C, ids.warrior, 11),
                spawn(w, C, ids.scout, 5),
                city,
            )
        },
    );
    let mut ai = NpcDriver::new();
    let mut rng = Rng::from_seed(42);
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_camps()
            .count(),
        0
    );
    ai.choose_command(&PlayerView::from_simulator(&sim, C).unwrap(), &mut rng);
    assert!(
        ai.state()
            .operations
            .iter()
            .any(|o| matches!(o,Scout{report:Some((id,_)),..} if *id==city))
    );
    assert!(
        !ai.state()
            .operations
            .iter()
            .any(|o| matches!(o, RaidCity { .. }))
    );
    for survive in [false, true] {
        let mut ai = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_turn(2);
        w.set_active_player(C);
        if survive {
            w.move_unit(scout, plot(10));
        } else {
            w.remove_unit(scout);
        }
        let mut rt = SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(!view.is_visible(plot(3)));
        let cmd = ai.choose_command(&view, &mut rng);
        assert_eq!(ai.state().operations.iter().any(|o|matches!(o,RaidCity{target_city,units,..} if *target_city==city && units.contains(&guard))),survive);
        if survive {
            assert!(matches!(cmd,Command::MoveUnit{unit,..} if unit==guard));
        }
        sim.execute(C, cmd).unwrap();
    }
}
