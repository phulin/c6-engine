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
    for (turn, plot, number, calls, seed) in
        [(1, 621, 1, 110, 470157467), (2, 995, 5, 120, 4247911497)]
    {
        runner.run_until(turn).unwrap();
        let s = runner.sim.state();
        assert_eq!(s.camps().len(), turn as usize);
        let tribe = s.tribes().last().unwrap();
        assert_eq!(
            (tribe.camp.index(), tribe.name.kind, tribe.name.number),
            (plot, TribeKind::Naval, number)
        );
        let rng = s.rng().gameplay;
        assert_eq!((rng.call_count(), rng.seed()), (calls, seed));
    }
}
