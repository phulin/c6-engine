//! Exact opening boundaries on the README Duel, saved just before activation.
use c6_core::PlayerId;
use c6_core::{CivicKind, PolicyKind, ResourceKind, TechKind};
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
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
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
        .with_runtime_verification(true)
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
    assert_eq!(rates, view.income_q8());
    assert_eq!(rates.research(), view.research_yields());
    assert_eq!(cities[0].yields().culture, 140);
    for extra in [-1, 0, 1] {
        let mut s = initial.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let mut p = w.player_mut(QIN).unwrap();
        p.set_current_tech(Some(t));
        p.set_current_civic(Some(c));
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
                p.set_science_overflow_precise(TICK);
                p.set_tech_progress_precise(t.index(), start);
            } else {
                p.set_culture_overflow_precise(TICK);
                p.set_civic_progress_precise(c.index(), start);
            }
        }
        p.set_lifetime_culture_precise(10_000 * CENT - (rates.culture + 1) * TICK);
        drop(p);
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
    w.edit_great_people(|gp| gp.current[class] = None);
    let mut p = w.player_mut(QIN).unwrap();
    let mut fractions = p.gp_fractions;
    fractions.earned[class] = 25;
    p.set_gp_fractions(fractions);
    p.set_faith_precise(254 * TICK);
    p.set_gold_precise(255 * TICK);
    drop(p);
    let mut sim = restore(&s);
    let v = PlayerView::from_simulator(&sim, QIN).unwrap();
    let rates = v.income_q8();
    assert_eq!(rates.faith, 2);
    let gold = (255 + rates.gold) * TICK - v.gold_budget().maintenance * CENT;
    sim.execute(ROME, Command::EndTurn).unwrap();
    let sim = restore(sim.state());
    let p = sim.state().players().get(QIN).unwrap();
    assert_eq!(p.gold_precise(), gold);
    assert_eq!(p.faith_precise(), 100 * CENT);
    assert_eq!(p.income_fractions.faith, 0);
}

#[test]
fn forecast_samples_castles_culture_and_god_king_tax_before_theology_retires_it() {
    let r = stock_rules();
    let mut s = start();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = w.state().players().get(QIN).unwrap().capital;
    let center = w.state().cities().get(city).unwrap().plot;
    let ring = w.state().board().geometry().neighbors_raw(center);
    let wall = r
        .improvements
        .iter()
        .find(|d| d.key == "great_wall")
        .unwrap()
        .kind;
    for plot in [ring[0], ring[1]] {
        w.set_improvement(plot, wall);
    }
    w.edit_city(city, |c| {
        c.worked_plots = vec![ring[0]];
        c.siphoned_gold = 2;
    });
    let theology = r.policy(PolicyKind::GodKing).obsolete_civic.unwrap();
    let mut p = w.player_mut(QIN).unwrap();
    p.insert_tech(TechKind::Masonry);
    p.insert_tech(TechKind::Construction);
    p.insert_civic(CivicKind::CodeOfLaws);
    p.set_current_tech(Some(TechKind::Castles));
    p.set_current_civic(Some(theology));
    p.set_science_overflow(100000);
    p.set_culture_overflow(100000);
    *p.active_policies_mut() = vec![PolicyKind::Discipline, PolicyKind::GodKing];
    drop(p);
    let mut sim = restore(&s);
    let v = PlayerView::from_simulator(&sim, QIN).unwrap();
    let initial = v.income_q8();
    let forecast = v.power_forecast(None).unwrap();
    assert_eq!(sim.state(), &s);
    let opening = &forecast.opening;
    assert_eq!(opening.technologies, [TechKind::Castles]);
    assert_eq!(opening.civics, [theology]);
    assert_eq!(opening.active_policies, [PolicyKind::Discipline]);
    assert_eq!(opening.tax.siphoned, 200);
    assert_eq!(forecast.gold_budget.siphoned, 0);
    assert_eq!(forecast.opening_income_q8.science, initial.science);
    assert!(forecast.opening_income_q8.culture > initial.culture);
    assert!(forecast.opening_income_q8.faith < initial.faith);
    assert!(opening.tax.income > forecast.gold_budget.income);
    sim.execute(ROME, Command::EndTurn).unwrap();
    let sim = restore(sim.state());
    let v = PlayerView::from_simulator(&sim, QIN).unwrap();
    let p = v.player();
    assert_eq!(p.active_policies, opening.active_policies);
    assert_eq!(p.gold_precise(), opening.gold_precise);
    assert_eq!(p.faith_precise(), opening.faith_precise);
    assert_eq!(v.gold_budget(), forecast.gold_budget);
    assert_eq!(v.city_power(city).unwrap(), forecast.cities[0]);
}

#[test]
fn forecasting_bronze_working_never_reports_a_hidden_iron_deposit() {
    let r = stock_rules();
    let mut s = start();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = w.state().players().get(QIN).unwrap().capital;
    let tile = w.state().cities().get(city).unwrap().plot;
    let mut p = w.player_mut(QIN).unwrap();
    p.set_current_tech(r.resource(ResourceKind::Iron).reveal_tech);
    p.set_science_overflow(100000);
    drop(p);
    for kind in [ResourceKind::Iron, ResourceKind::NONE] {
        w.set_resource(tile, kind);
        let sim = restore(w.state());
        let v = PlayerView::from_simulator(&sim, QIN).unwrap();
        assert!(v.power_forecast(None).is_none());
        assert_eq!(sim.state(), w.state());
    }
}
