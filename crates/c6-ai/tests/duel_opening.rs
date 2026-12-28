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
    // Bologna breaks a production tie before the first camp. Both minors
    // draw twice for patrols before the second camp.
    let selectors: [&[(usize, u16, u16)]; 2] =
        [&[(3, 2, 1)], &[(2, 6, 0), (2, 6, 1), (3, 5, 2), (3, 4, 3)]];
    for (turn, plot, kind, number, calls, seed) in [
        (1, 184, TribeKind::Melee, 7, 111, 3356693560),
        (2, 823, TribeKind::Cavalry, 8, 125, 510737498),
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
