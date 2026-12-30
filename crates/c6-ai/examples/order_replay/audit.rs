use c6_sim::Simulator;
use c6_sim::state::PlayerKind;
use serde_json::json;

/// Mirror map_replay's native sight layers and Unit v28 fields for majors and city-states.
pub(super) fn report(sim: &Simulator, phase: &str) {
    let players = seats(sim);
    println!(
        "C6_AUDIT {}",
        json!({"phase":phase,"players":players,"centers":super::combat::centers(sim)})
    );
}

fn seats(sim: &Simulator) -> Vec<serde_json::Value> {
    let state = sim.state();
    state
        .players()
        .iter()
        .filter(|(_, p)| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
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
        .collect()
}

#[test]
fn duel_includes_both_minor_rosters_in_native_order() {
    let players = seats(&super::duel());
    assert_eq!(players.len(), 4);
    for (seat, plots) in [(2, [516, 515, 560]), (3, [501, 500, 545])] {
        let units = players[seat]["units"].as_array().unwrap();
        assert_eq!(units.len(), plots.len());
        for (unit, plot) in units.iter().zip(plots) {
            assert_eq!(unit[1], plot);
        }
    }
}
