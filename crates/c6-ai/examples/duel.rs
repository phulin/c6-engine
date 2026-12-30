//! Play the README's stock match through victory with both major policies.
use c6_ai::stock_heuristic_runner;
use c6_rules::Leader;
use c6_sim::{MatchConfig, Simulator};

fn main() {
    let cfg = MatchConfig::default();
    let leaders = [Leader::Trajan, Leader::QinShiHuang];
    let limit = cfg.turn_limit;
    println!(
        "{leaders:?} on {:?}, seed {}, map seed {}",
        cfg.profile, cfg.seed, cfg.map_seed
    );
    let sim = Simulator::new_stock_with_setup(
        cfg,
        c6_sim::StockSetup {
            leaders: &leaders,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in sim.state().players().iter() {
        if let Some(identity) = player.city_state {
            println!("City-state: {identity:?}");
        }
    }

    let mut runner = stock_heuristic_runner(sim);
    let stats = runner
        .run_until_observed(limit, |actor, _, _, forced| {
            assert!(!forced, "{actor:?} hit the activation command limit");
        })
        .unwrap_or_else(|err| {
            panic!(
                "Turn {}, {:?}: {err:?}",
                runner.sim.state().turn(),
                runner.sim.state().active_player()
            )
        });
    let victory = stats
        .victory
        .expect("expected a winner by score adjudication");
    let winner = runner
        .sim
        .state()
        .players()
        .get(victory.winner)
        .unwrap()
        .leader
        .unwrap();
    println!(
        "Turn {} after {} commands: {winner:?} wins by {:?}",
        victory.turn, stats.commands_executed, victory.kind
    );
}
