//! Exact opening boundaries on the README Duel, saved just before activation.
use c6_core::PlayerId;
use c6_core::{CivicKind, TechKind};
use c6_rules::{GreatPersonClass, Leader, stock_rules};
use c6_sim::state::{
    GameState,
    income::{CENT, TICK},
};
use c6_sim::{Command, Simulator, economy, lifecycle, progression};
use c6_view::PlayerView;
const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);

fn start() -> GameState {
    let r = stock_rules();
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let settler = *w
        .state()
        .players()
        .get(QIN)
        .unwrap()
        .units
        .iter()
        .find(|&&id| w.state().units().get(id).unwrap().kind == c6_core::UnitKind::Settler)
        .unwrap();
    let plot = lifecycle::can_found_city(r, w.state(), QIN, settler).unwrap();
    let city = lifecycle::apply_found_city(&mut w, QIN, settler, plot, String::new());
    w.edit_city(city, |c| c.project_yields_q8 = [1, 1, 1, 1]);
    s
}
fn restore(s: &GameState) -> Simulator {
    Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(s).unwrap()).unwrap())
}

#[test]
fn checkpoint_one_tick_either_side_of_both_discoveries() {
    let (t, c) = (TechKind::Mining, CivicKind::CodeOfLaws);
    let initial = start();
    let preview = restore(&initial);
    let view = PlayerView::from_simulator(&preview, QIN).unwrap();
    let (rates, cities) = view.income_and_production();
    // Palace, one citizen and a single project tick, then Prince's 8%.
    assert_eq!((rates.science, rates.culture), (641 + 51, 333 + 26));
    assert_eq!(rates, view.income_and_production().0);
    assert_eq!(
        rates.research(),
        c6_sim::economy::treasury::research_yields(preview.rules(), preview.state(), QIN)
    );
    assert_eq!(cities[0].yields().culture, 140);
    for extra in [-1, 0, 1] {
        let mut s = initial.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        {
            w.set_current_tech(QIN, Some(t));
            w.set_current_civic(QIN, Some(c));
            for (cost, rate, tech) in [
                (view.technology_cost(t).unwrap(), rates.science, true),
                (view.civic_cost(c).unwrap(), rates.culture, false),
            ] {
                let start = i64::from(cost) * CENT - (rate + 1 - extra) * TICK;
                assert_eq!(
                    economy::research_turns(cost, start + TICK, rate),
                    if extra < 0 { 2 } else { 1 }
                );
                if tech {
                    w.set_science_overflow_precise(QIN, TICK);
                    w.set_tech_progress_precise(QIN, t.index(), start);
                } else {
                    w.set_culture_overflow_precise(QIN, TICK);
                    w.set_civic_progress_precise(QIN, c.index(), start);
                }
            }
            w.set_lifetime_culture_precise(QIN, 10_000 * CENT - (rates.culture + 1) * TICK);
        };

        let mut sim = restore(&s);
        sim.execute(ROME, Command::EndTurn).unwrap();
        let sim = restore(sim.state());
        let p = sim.state().players().get(QIN).unwrap();
        assert_eq!((p.has_tech(t), p.has_civic(c)), (extra >= 0, extra >= 0));
        assert_eq!(p.science_overflow_precise(), extra.max(0) * TICK);
        assert_eq!(p.culture_overflow_precise(), extra.max(0) * TICK);
        assert_eq!(
            p.lifetime_culture_precise(),
            10_000 * CENT - extra.max(0) * TICK
        );
        assert_eq!(
            progression::culture::domestic_tourists(sim.state(), QIN),
            i64::from(extra <= 0)
        );
        if extra < 0 {
            assert_eq!(p.tech_progress_precise(t.index()), 2500 * CENT - TICK);
            assert_eq!(p.civic_progress_precise(c.index()), 2000 * CENT - TICK);
        }
    }
}

#[test]
fn unused_points_and_projects_join_the_same_balances_before_rounding() {
    let mut s = start();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let class = GreatPersonClass::Scientist as usize;
    w.great_people_mut().current[class] = None;
    {
        let mut fractions = w.state().players().get(QIN).unwrap().gp_fractions;
        fractions.earned[class] = 25;
        w.set_gp_fractions(QIN, fractions);
        w.set_faith_precise(QIN, 254 * TICK);
        w.set_gold_precise(QIN, 255 * TICK);
    };

    let mut sim = restore(&s);
    let v = PlayerView::from_simulator(&sim, QIN).unwrap();
    let rates = v.income_and_production().0;
    assert_eq!(rates.faith, 2);
    let gold = (255 + rates.gold) * TICK
        - c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), QIN).maintenance * CENT;
    sim.execute(ROME, Command::EndTurn).unwrap();
    let sim = restore(sim.state());
    let p = sim.state().players().get(QIN).unwrap();
    assert_eq!(p.gold_precise(), gold);
    assert_eq!(p.faith_precise(), 100 * CENT);
    assert_eq!(p.income_fractions.faith, 0);
}
