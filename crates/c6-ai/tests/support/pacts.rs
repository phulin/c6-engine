use super::*;
use c6_rules::Alliance;
use c6_sim::diplomacy;
use c6_sim::state::diplomacy::{Deal, Terms};

pub(crate) fn agreement(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId, kind: Option<Alliance>) {
    w.set_met(a, b);
    w.add_deal(Deal {
        from: a,
        to: b,
        active: true,
        expires: 31,
        terms: Terms {
            friendship: kind.is_none(),
            alliance: kind,
            ..Default::default()
        },
    });
}

pub(crate) fn reload(sim: &Simulator, actor: PlayerId, turn: u32) -> Simulator {
    let mut state: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn);
    w.set_active_player(actor);
    Simulator::from_snapshot(state)
}

pub(crate) fn accept_peace(sim: &mut Simulator, from: PlayerId, to: PlayerId) {
    assert!(sim.state().is_at_war(from, to));
    let turn = sim.state().turn();
    *sim = reload(sim, to, turn);
    sim.execute(to, Command::Deal(diplomacy::deals::Order::Accept { from }))
        .unwrap();
    *sim = reload(sim, from, turn);
}
