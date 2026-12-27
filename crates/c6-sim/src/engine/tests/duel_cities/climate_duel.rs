//! Stock seed-one hazards, with the industrial emissions history staged.
use super::*;
use crate::{GameEvent, climate};
use c6_core::{BitMask64, PlotId, RouteTier};
use c6_rules::{
    Terrain,
    disasters::{Severity, Source},
};

fn checkpoint(s: &GameState) -> Simulator {
    let sim =
        Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap())
            .with_runtime_verification(true);
    assert_eq!(sim.state().rng(), s.rng());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    sim
}

#[test]
fn major_unit_sight_names_each_hazard_once_even_after_orbital_mapping() {
    let mut sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .with_runtime_verification(true);
    let (r, ids) = stock_rules();
    let hazards = &sim.state().climate().disasters;
    assert_eq!(hazards.rivers.len(), 7);
    assert_eq!(
        hazards
            .rivers
            .iter()
            .filter(|river| river.named)
            .map(|river| river.id)
            .collect::<Vec<_>>(),
        [1]
    );
    assert_eq!(sim.state().board().floodplains().count(), 38);
    assert_eq!(
        hazards.volcanoes.iter().map(|v| v.plot).collect::<Vec<_>>(),
        [PlotId::new(428), PlotId::new(451)]
    );
    let volcano = hazards.volcanoes[0].plot;
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::survey_world(r, &mut w, ROME);
    assert!(
        w.state()
            .players()
            .get(ROME)
            .unwrap()
            .discovered
            .contains(volcano.index())
    );
    assert!(!w.state().climate().disasters.volcanoes[0].named);
    // This bank is also in sight of Mohenjo-Daro's settler. Isolate
    // synchronized name draws from the first contact quest selection.
    w.set_met(ROME, PlayerId::new(2));
    let named = |s: &GameState| {
        let hazards = &s.climate().disasters;
        hazards.rivers.iter().filter(|r| r.named).count()
            + hazards.volcanoes.iter().filter(|v| v.named).count()
    };
    let before = named(w.state());
    let start = w.state().rng().gameplay;
    // The bank immediately east of the volcano belongs to river two.
    let p = PlotId::new(429);
    let id = spawn_unit(r, &mut w, ROME, ids.scout, p, None);
    sim.publish_sight();
    let s = sim.state();
    let hazards = &s.climate().disasters;
    assert!(hazards.volcanoes[0].named);
    assert!(hazards.river(2).unwrap().named);
    assert!(named(s) >= before + 2, "{hazards:?}");
    let mut expected = start;
    for _ in before..named(s) {
        expected.advance();
    }
    assert_eq!(s.rng().gameplay, expected);
    let mut replay = checkpoint(s);
    let mut w = replay.state.world_mut(&mut replay.deltas);
    visibility::refresh_all(r, &mut w, &mut replay.runtime);
    visibility::verify_sight(r, w.state(), &replay.runtime, BitMask64::bit(ROME.index()));
    assert_eq!(w.state().rng().gameplay, expected);
    w.remove_unit(id);
    replay.publish_sight();
    spawn_unit(
        r,
        &mut replay.state.world_mut(&mut replay.deltas),
        ROME,
        ids.scout,
        p,
        None,
    );
    replay.publish_sight();
    assert_eq!(replay.state().rng().gameplay, expected);
}

fn phase(sim: &mut Simulator, phase: u8) {
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let mut events = Vec::new();
    w.set_turn(300 + u32::from(phase));
    climate::advance(&sim.rules, &mut w, &mut events);
    assert_eq!(events, [GameEvent::ClimatePhaseChanged { phase }]);
    let c = w.state().climate();
    assert_eq!(c.disasters.history.last().unwrap().source, Source::SeaLevel);
    assert_eq!(
        c.disasters.history.last().unwrap().severity,
        Severity::Phase(phase)
    );
    sim.runtime.sync_spatial(&sim.state, &mut sim.deltas);
    sim.publish_sight();
    sim.runtime.verify_matches_rebuild(&sim.state).unwrap();
}

#[test]
fn coal_drives_all_seven_phases_and_a_captured_barrier_preserves_repaired_land() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let farm = PlotId::new(697);
    let campus = PlotId::new(784);
    let barrier = r
        .buildings
        .iter()
        .find(|b| b.blocks_coastal_flooding)
        .unwrap()
        .kind;
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(300);
    assert_eq!(w.state().board().lowland_order().len(), 29);
    assert_eq!(w.state().climate().melting_ice.len(), 260);
    for p in [farm, campus] {
        climate::coast::claim(r, &mut w, city, p);
    }
    w.set_improvement(farm, ids.farm);
    w.set_route(farm, RouteTier::Railroad);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: ids.campus,
            plot: campus,
        },
    );
    economy::complete_item(r, &mut w, &rt, city, ProductionItem::Building(ids.library));
    let district = w.state().board().district(campus).unwrap();
    // The final two half-weight unit payments take the Duel above four
    // degrees after the 20% deforestation discount.
    climate::consume(r, &mut w, ROME, ids.coal, 762, climate::Usage::Power);
    for _ in 0..2 {
        climate::consume(r, &mut w, ROME, ids.coal, 1, climate::Usage::Unit);
    }
    let mut sim = checkpoint(&state);
    for n in 1..=3 {
        phase(&mut sim, n);
    }
    let s = sim.state();
    assert_eq!(s.climate().total_co2(r, s.game_speed()), 2001);
    assert_eq!(s.board().flooded_count(), 19);
    assert!(s.board().is_flooded(farm));
    assert!(s.board().is_improvement_pillaged(farm));
    assert!(s.board().is_route_pillaged(farm));
    assert!(s.districts().get(district).unwrap().pillaged);
    assert_eq!(
        economy::forecast_building(r, s, s.cities().get(city).unwrap(), ids.library),
        None
    );
    assert!(economy::can_produce(r, s, city, ProductionItem::RepairDistrict(district)).is_err());
    let mut protected = checkpoint(s);
    let mut repeat = checkpoint(s);
    for n in 4..=7 {
        phase(&mut sim, n);
        phase(&mut repeat, n);
        assert_eq!(sim.state(), repeat.state());
    }
    assert_eq!(sim.state().board().submerged_count(), 29);
    assert_eq!(sim.state().board().terrain(campus), Terrain::Coast);
    assert!(sim.state().districts().get(district).is_none());
    assert!(
        !sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_building(ids.library)
    );
    assert!(sim.state().climate().melting_ice.is_empty());
    let mut w = protected.state.world_mut(&mut protected.deltas);
    economy::complete_item(
        r,
        &mut w,
        &protected.runtime,
        city,
        ProductionItem::Building(barrier),
    );
    assert!(!w.state().board().is_flooded(farm));
    assert!(w.state().board().is_improvement_pillaged(farm));
    let builder = spawn_unit(r, &mut w, ROME, ids.builder, farm, None);
    let action = economy::actions::prepare_builder_action(
        r,
        w.state(),
        ROME,
        builder,
        crate::BuilderAction::RepairImprovement,
    )
    .unwrap();
    economy::actions::apply_builder_action(r, &mut w, &protected.runtime, ROME, action);
    economy::can_produce(r, w.state(), city, ProductionItem::RepairDistrict(district)).unwrap();
    economy::complete_item(
        r,
        &mut w,
        &protected.runtime,
        city,
        ProductionItem::RepairDistrict(district),
    );
    assert_eq!(
        economy::forecast_building(
            r,
            w.state(),
            w.state().cities().get(city).unwrap(),
            ids.library
        ),
        Some(ProductionItem::RepairBuilding(ids.library))
    );
    w.remove_unit(builder);
    w.set_war(CHINA, ROME, true);
    capture(&mut w, city, CHINA);
    assert!(w.state().cities().get(city).unwrap().has_building(barrier));
    let mut protected = checkpoint(w.state());
    for n in 4..=7 {
        phase(&mut protected, n);
    }
    let s = protected.state();
    assert_eq!(s.board().owner(farm), Some(CHINA));
    assert_eq!(s.board().improvement(farm), Some(ids.farm));
    assert!(!s.board().is_improvement_pillaged(farm));
    assert_eq!(s.board().district(campus), Some(district));
    assert!(!s.districts().get(district).unwrap().pillaged);
    assert!(
        s.cities()
            .get(city)
            .unwrap()
            .pillaged_buildings
            .contains(ids.library.index())
    );
    assert_eq!(s.climate().total_co2(r, s.game_speed()), 2001);
}

#[test]
fn meteor_replacing_external_improvement_removes_remote_sight() {
    let mut sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .with_runtime_verification(true);
    let (_, ids) = stock_rules();
    let p = PlotId::new(429);
    let visible = |s: &GameState| s.players().get(ROME).unwrap().visible.contains(p.index());
    assert!(!visible(sim.state()));
    assert_eq!(sim.state().board().owner(p), None);
    sim.state
        .world_mut(&mut sim.deltas)
        .set_improvement_by(p, ids.mine, Some(ROME));
    sim.publish_sight();
    assert!(visible(sim.state()));
    assert!(!sim.state().climate().disasters.river(2).unwrap().named);
    let mut sim = checkpoint(sim.state());
    sim.state.world_mut(&mut sim.deltas).place_meteor(p);
    sim.publish_sight();
    assert!(sim.state().board().has_meteor(p));
    assert!(!visible(sim.state()));
    assert_eq!(sim.state().board().improvement_owner(p), None);
    checkpoint(sim.state());
}
