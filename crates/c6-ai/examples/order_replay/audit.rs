use c6_sim::Simulator;
use serde_json::json;

/// Mirror map_replay's native sight layers and Unit v28 fields for both majors.
pub(super) fn report(sim: &Simulator, phase: &str) {
    let state = sim.state();
    let players = state
        .players()
        .iter()
        .take(2)
        .map(|(_, p)| {
            let units = p
                .units_in_slot_order()
                .map(|id| {
                    let u = state.units().get(id).unwrap();
                    json!([
                        sim.rules().unit(u.kind).key,
                        u.plot.index(),
                        u.hp,
                        u.fortified_turns,
                        u.movement.q8(),
                        u.attacks_remaining,
                        u.charges
                    ])
                })
                .collect::<Vec<_>>();
            json!({"units":units, "visible":p.visible.iter_ones().collect::<Vec<_>>(),
            "discovered":p.discovered.iter_ones().collect::<Vec<_>>()})
        })
        .collect::<Vec<_>>();
    println!("C6_AUDIT {}", json!({"phase":phase,"players":players}));
}
