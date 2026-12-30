use super::*;

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_route_71_reaches_its_destination_before_orders() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let pair: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let partner = PlayerId::new(5);
    // Directed edge 71, recovered from the v3 trade graph by faith_218.py.
    // Replay the last two steps on the recorded path. No search for the
    // original corridor, or inference of orders on either owner's turn.
    let path = [
        3096, 3097, 3098, 3099, 3100, 3101, 3017, 2934, 2850, 2767, 2683, 2600, 2601,
    ]
    .map(PlotId::new);
    let [origin, destination] = [(actor, path[0]), (partner, path[12])].map(|(p, plot)| {
        assert_eq!(
            num(&pair["end"]["plots"][plot.index()]["saved_owner"]),
            p.index() as u32
        );
        crate::lifecycle::apply_found_city(&mut w, p, UnitId::NONE, plot, String::new())
    });
    w.set_turn(146);
    w.set_met(actor, partner);
    w.player_mut(actor)
        .unwrap()
        .insert_tech(c6_core::TechKind::Shipbuilding);
    let trader = crate::world::spawn_unit(&mut w, actor, c6_core::UnitKind::Trader, path[11], None);
    w.add_trade_route(crate::state::TradeRoute {
        owner: actor,
        origin,
        destination,
        trader_unit: trader,
        path: path.to_vec(),
        started_turn: 135,
        turns_remaining: 13,
    });
    let mut sim = Simulator::from_snapshot(state);
    sim.finish_activation(actor, &mut vec![]);
    assert_eq!(sim.state().units().get(trader).unwrap().plot, path[12]);
    // Skip the other seats. Resume at Indonesia's turn 147 unit readiness.
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_turn(147);
    w.set_active_player(actor);
    let mut sim = Simulator::from_snapshot(state);
    sim.continue_activation(actor, &mut vec![]);
    let unit = sim.state().units().get(trader).unwrap();
    assert_eq!(unit.plot, path[12]);
    assert!(!unit.movement.is_zero());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(sim.snapshot());
    sim.finish_activation(actor, &mut vec![]);
    assert_eq!(sim.state().units().get(trader).unwrap().plot, path[11]);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
