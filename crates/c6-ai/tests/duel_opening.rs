use c6_rules::{Leader, barbarians::TribeKind};
use c6_sim::{MatchConfig, Simulator};

// Regression for the README driver. The stock setup consumes its draws
// before either the major orders or the first camp placement.
#[test]
fn duel_first_two_camps_follow_the_opening_draws() {
    let mut runner = c6_ai::stock_heuristic_runner(Simulator::new_stock_with_leaders(
        MatchConfig::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    ));
    assert!(runner.sim.state().camps().is_empty());
    let initial = runner.sim.state().rng().gameplay;
    assert_eq!((initial.call_count(), initial.seed()), (919, 1541861808));
    // The three barbarian grants each select research before camp
    // placement. Each city-state then rolls twice on its second patrol.
    let selectors: [&[(usize, u16, u16)]; 2] = [
        &[(4, 5, 0), (4, 6, 4), (4, 5, 1)],
        &[(2, 6, 2), (2, 6, 2), (3, 5, 4), (3, 5, 4)],
    ];
    for (turn, plot, kind, number, calls, seed) in [
        (1, 762, TribeKind::Melee, 4, 928, 941507425),
        (2, 433, TribeKind::Naval, 1, 942, 1470285147),
    ] {
        let mut draws = Vec::new();
        runner
            .run_until_decisions(turn, |actor, _, decision, forced| {
                assert!(!forced);
                for &(bound, roll) in decision.draws() {
                    draws.push((actor.index(), bound, roll));
                }
            })
            .unwrap();
        assert_eq!(draws, selectors[turn as usize - 1]);
        let s = runner.sim.state();
        assert_eq!(s.camps().len(), turn as usize);
        let tribe = s.tribes().last().unwrap();
        assert_eq!(
            (tribe.camp.index(), tribe.name.kind, tribe.name.number),
            (plot, kind, number)
        );
        let rng = s.rng().gameplay;
        assert_eq!((rng.call_count(), rng.seed()), (calls, seed));
    }
}
