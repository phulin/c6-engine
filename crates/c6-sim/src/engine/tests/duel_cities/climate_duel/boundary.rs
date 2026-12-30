//! World events enter between two player activations. Check both the income
//! taken before AssignCitizens and the next turn's jobs after a checkpoint.
use super::*;
use crate::{BuilderAction, Command, UnitOrder};
use c6_core::{StockRng, Yields};

#[test]
fn river_damage_reprices_the_worked_farm_before_qin_moves_the_worker() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let farm = PlotId::new(492);
    let bank = PlotId::new(448);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Both grassland banks have accumulated food from earlier floods.
    for p in [farm, bank] {
        assert_eq!(w.state().board().floodplain_rivers(p)[0].river, 1);
        climate::coast::claim(&mut w, city, p);
        w.add_fertility(p, Yields::whole(2, 0, 0, 0, 0, 0));
    }
    w.set_improvement(farm, c6_core::ImprovementKind::Farm);
    let builder = spawn_unit(&mut w, CHINA, c6_core::UnitKind::Builder, farm, None);
    w.edit_city(city, |c| c.citizen_focus = CitizenFocus::Food);
    economy::reassign_citizens(&mut w, city);
    let jobs = |s: &GameState| s.cities().get(city).unwrap().worked_plots.clone();
    assert_eq!(jobs(w.state()), [farm]);
    visibility::refresh_all(&mut w);
    // Select the first moderate flood interval, preserving the actual
    // five-plot river and the stock roster of eligible hazards.
    *w.gameplay_rng() = StockRng::from_seed(600);
    let mut live = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut resumed = checkpoint(live.state());
    for sim in [&mut live, &mut resumed] {
        sim.runtime_mut().trace = Some(vec![]);
        let mut events = Vec::new();
        let last = sim
            .state()
            .players()
            .iter()
            .find(|(_, p)| p.kind == crate::state::PlayerKind::Barbarian)
            .unwrap()
            .0;
        sim.advance_roster(last);
        events.extend(sim.runtime_mut().take_trace());
        let s = sim.state();
        let event = s.climate().disasters.history.last().unwrap();
        assert_eq!(
            (event.source, event.severity, event.river),
            (Source::River, Severity::Minor, Some(1))
        );
        assert!(events.contains(&crate::Observation::Disaster(*event)));
        assert_eq!(event.tiles_damaged, 1);
        assert!(s.board().is_improvement_pillaged(farm));
        // One volcano activity roll, one ticket, two damage rows, three yield rows. Every row
        // rolls for all five plots, including nonmatching terrain. Rome then consumes one opening draw.
        assert_eq!(s.rng().gameplay.call_count(), 28);
        assert_eq!(s.rng().gameplay.seed(), 2_920_562_636);
        assert_eq!(s.climate().disasters.fertility(bank).food, 300);
        assert_eq!(s.climate().disasters.fertility(farm).food, 200);
        assert_eq!(jobs(s), [farm]);
    }
    assert_eq!(live.state(), resumed.state());
    let growth = economy::growth_forecast(r, live.state(), city).unwrap();
    resumed = checkpoint(live.state());
    let repair = Command::Unit(UnitOrder::BuilderAction {
        builder,
        action: BuilderAction::RepairImprovement,
    });
    for sim in [&mut live, &mut resumed] {
        sim.finish_activation(ROME);
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(
            i64::from(c.food_stored) * 64 + i64::from(c.food_fraction),
            growth.change_q8 * 25
        );
        assert_eq!(jobs(s), [bank]);
        assert!(economy::growth_forecast(r, s, city).unwrap().change_q8 > growth.change_q8);
        let charges = s.units().get(builder).unwrap().charges;
        sim.execute(CHINA, repair.clone()).unwrap();
        let s = sim.state();
        assert_eq!(s.units().get(builder).unwrap().charges, charges);
        assert!(!s.board().is_improvement_pillaged(farm));
        assert_eq!(jobs(s), [bank]);
    }
    assert_eq!(live.state(), resumed.state());
}
