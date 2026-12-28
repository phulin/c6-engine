//! Opening outposts for scripts/native/camps_replay.py.
use c6_sim::Simulator;
use c6_state::PlayerKind;
use serde_json::json;

pub(super) fn report(sim: &Simulator) {
    let state = sim.state();
    let tribes: Vec<_> = state
        .tribes()
        .iter()
        .map(|t| {
            json!({
                "plot": t.camp.index(),
                "name": t.name,
                "alive": t.alive,
                "boldness": t.boldness,
                "military_count": t.military_count,
                "military_turns": t.military_turns,
                "scouts": u8::from(t.scout.is_some()),
                "scout_turns": t.scout_turns,
                "interval": t.name.kind.interval(),
                "ranged_percent": t.name.ranged_percent(),
                "needed": t.needed,
                "attack": t.muster.is_some() || t.expedition.is_some(),
            })
        })
        .collect();
    let (_, player) = state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap();
    let units: Vec<_> = player
        .units
        .iter()
        .map(|&id| {
            let u = state.units().get(id).unwrap();
            json!([
                sim.rules().unit(u.kind).key,
                u.plot.index(),
                u.hp,
                u.fortified_turns,
                u.movement.q8(),
                u.attacks_remaining
            ])
        })
        .collect();
    println!(
        "C6_CAMPS {}",
        json!({"turn":state.turn(),"tribes":tribes,"units":units})
    );
}
