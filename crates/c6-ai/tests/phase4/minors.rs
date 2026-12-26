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
