use super::*;
use crate::state::income::{CENT, TICK};

#[test]
fn aggregate_project_ticks_before_display_and_bank_them_with_no_selection() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let first = capital(w.state(), CHINA);
    let center = w.state().cities().get(first).unwrap().plot;
    let b = w.state().board();
    let plot = b
        .geometry()
        .neighborhood(center, 6)
        .find(|&p| {
            b.geometry().distance(center, p) >= 4
                && b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.resource(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    let settler = spawn_unit(r, &mut w, CHINA, i.settler, plot, None);
    lifecycle::can_found_city(r, w.state(), CHINA, settler).unwrap();
    let second = lifecycle::apply_found_city(r, i, &mut w, CHINA, settler, plot, String::new());
    for city in [first, second] {
        w.edit_city(city, |c| {
            c.worked_plots.clear();
            c.project_yields_q8 = [0, 2, 2, 0];
        });
        assert_eq!(economy::city_yields(r, w.state(), city).faith, 0);
    }
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_current_tech(None);
    p.set_science_overflow_precise(TICK);
    p.set_faith(0);
    drop(p);
    let opening = economy::treasury::budget(r, i, w.state(), CHINA, |_, _| {});
    assert_eq!(opening.total.faith, 4);
    // Two unassigned citizens earn half a gold apiece before Prince.
    // The second city loses ten percentage points for missing amenities.
    assert_eq!(economy::city_net_amenities(r, w.state(), second), -1);
    assert_eq!(opening.total.gold, (1408 + 281) + (128 + 12));
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.finish_activation(ROME, &mut Vec::new());
    let p = sim.state().players().get(CHINA).unwrap();
    assert_eq!(p.faith_precise(), 4 * TICK);
    assert_eq!(p.treasury_income.net, opening.net_precise());
    assert_eq!(p.treasury_income.excluding_trade, opening.total.gold * TICK);
    assert_eq!(
        p.science_overflow_precise(),
        (opening.total.science + 1) * TICK
    );
}

#[test]
fn a_single_tick_below_minus_nine_reaches_the_next_disband_line() {
    let (r, _) = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (initial, penalty) in [(TICK, 1), (0, 2)] {
        w.player_mut(CHINA).unwrap().set_gold_precise(initial);
        economy::treasury::settle_precise(r, &mut w, CHINA, -900 * CENT - TICK, 0, &mut Vec::new());
        let p = w.state().players().get(CHINA).unwrap();
        assert_eq!(p.bankruptcy_amenities, penalty);
        assert_eq!(p.gold_precise(), 0);
    }
}
