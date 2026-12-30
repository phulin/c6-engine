//! Stock seed-one hazards, with the industrial emissions history staged.
use super::*;
use crate::{GameEvent, climate};
use c6_core::{BitMask64, PlotId, RouteTier};
use c6_rules::{
    Terrain,
    disasters::{Severity, Source},
};

pub(super) fn checkpoint(s: &GameState) -> Simulator {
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
    sim.runtime
        .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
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
    w.player_mut(ROME).unwrap().insert_tech(ids.writing);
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

#[test]
fn submerged_wonders_lose_their_effects_but_still_count_against_world_limits() {
    use c6_rules::WorkKind;
    use c6_state::works::{Slot, Venue, Work};
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let pyramids = PlotId::new(697);
    let library = PlotId::new(784);
    let writing = r
        .wonders
        .iter()
        .find(|d| d.work_slots > 0 && d.collection.accepts(0, WorkKind::Writing, None))
        .unwrap()
        .kind;
    for (kind, plot) in [(i.pyramids, pyramids), (writing, library)] {
        climate::coast::claim(r, &mut w, city, plot);
        w.complete_wonder(kind, city, plot);
    }
    let venue = Venue::Wonder(writing);
    w.edit_city(city, |c| c.venues.push(venue));
    w.edit_works(city, |works| {
        works.push(Work {
            authorship: None,
            relic: None,
            artifact: None,
            kind: WorkKind::Writing,
            creator: c6_core::UnitId::NONE,
            slot: Slot {
                city,
                venue,
                index: 0,
            },
            movable_on: 0,
        })
    });
    let builder = spawn_unit(r, &mut w, ROME, i.builder, pyramids, None);
    w.edit_unit(builder, |u| u.charges = 1);
    climate::consume(r, &mut w, ROME, i.coal, 1000, climate::Usage::Power);
    let mut sim = checkpoint(w.state());
    for n in 1..=3 {
        phase(&mut sim, n);
    }
    let s = sim.state();
    // Moderate Duel, 5.248 degrees, 5000 draw weight including blanks.
    // Warmth adds 2*13 + 2*18 to the 138 storm weight and 31 to 70 drought.
    let odds = s.climate().hazard_chances;
    // Each fire starts at weight 15 and gains 39. The two types share
    // a category, while the unmodified meteor weight is less than 1%.
    assert_eq!((odds.fire, odds.fire_from_warming, odds.one_off), (2, 1, 0));
    assert_eq!((odds.storm, odds.storm_from_warming), (4, 1));
    assert_eq!((odds.drought, odds.drought_from_warming), (2, 0));
    assert!(s.board().is_flooded(pyramids));
    assert!(s.board().is_flooded(library));
    assert_eq!(s.wonder_city(i.pyramids), Some(city));
    assert_eq!(s.cities().get(city).unwrap().works.len(), 1);
    assert_eq!(s.units().get(builder).unwrap().charges, 1);
    let mut protected = checkpoint(s);
    let barrier = r
        .buildings
        .iter()
        .find(|d| d.blocks_coastal_flooding)
        .unwrap()
        .kind;
    let mut w = protected.state.world_mut(&mut protected.deltas);
    economy::complete_item(
        r,
        &mut w,
        &protected.runtime,
        city,
        ProductionItem::Building(barrier),
    );
    for n in 4..=7 {
        phase(&mut sim, n);
        phase(&mut protected, n);
    }
    assert!(protected.state().units().get(builder).is_some());
    assert_eq!(protected.state().wonder_city(writing), Some(city));
    assert_eq!(protected.state().cities().get(city).unwrap().works.len(), 1);
    let restored = checkpoint(sim.state());
    let s = restored.state();
    assert!(s.units().get(builder).is_none());
    let c = s.cities().get(city).unwrap();
    assert!(!c.venues.contains(&venue));
    assert!(c.works.is_empty());
    for (kind, plot) in [(i.pyramids, pyramids), (writing, library)] {
        assert!(s.board().is_submerged(plot));
        assert_eq!(s.board().wonder(plot), None);
        assert_eq!(s.wonder_city(kind), None);
        assert!(s.wonder_ever_built(kind));
        assert_eq!(
            economy::can_produce(
                r,
                s,
                capital(s, CHINA),
                ProductionItem::Wonder { kind, plot }
            ),
            Err("wonder already built")
        );
    }
}

#[test]
fn observed_builder_chop_adds_two_removals_and_changes_the_first_warming_rate() {
    use crate::{BuilderAction, Command, UnitOrder};
    use c6_state::climate::Deforestation;
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let plot = PlotId::new(697);
    climate::coast::claim(r, &mut w, city, plot);
    w.set_feature(plot, c6_rules::Feature::Woods);
    w.set_met(ROME, PlayerId::new(4));
    w.player_mut(ROME).unwrap().insert_tech(i.mining);
    let builder = spawn_unit(r, &mut w, ROME, i.builder, plot, None);
    let threshold = (w.state().climate().initial_removable.unwrap() + 9) / 10;
    w.edit_climate(|c| c.removed_features = threshold - 2);
    climate::consume(r, &mut w, ROME, i.coal, 150, climate::Usage::Power);
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: BuilderAction::RemoveFeature,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().climate().removed_features, threshold);
    phase(&mut sim, 1);
    let c = sim.state().climate();
    assert_eq!(c.deforestation, Some(Deforestation::Expected));
    assert_eq!(c.modifier_percent, 10);
    assert_eq!(c.total_co2(r, sim.state().game_speed()), 541);
    checkpoint(sim.state());
}

#[test]
fn planted_woods_dispatch_the_terrain_change_but_miss_the_forest_hash_gate() {
    use crate::{BuilderAction, Command, UnitOrder};
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let plot = PlotId::new(697);
    climate::coast::claim(r, &mut w, city, plot);
    w.set_terrain(plot, Terrain::Grassland, false);
    w.set_resource(plot, c6_core::ResourceKind::NONE);
    w.set_feature(plot, c6_rules::Feature::None);
    w.player_mut(ROME)
        .unwrap()
        .insert_civic(r.forest_planting.unwrap());
    let builder = spawn_unit(r, &mut w, ROME, i.builder, plot, None);
    w.set_met(ROME, PlayerId::new(4));
    let before = w.state().climate().removed_features;
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: BuilderAction::PlantForest,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().board().feature(plot), c6_rules::Feature::Woods);
    let c = sim.state().climate();
    assert_eq!((c.removed_features, c.planted_woods), (before + 1, 0));
    checkpoint(sim.state());
}

#[test]
fn radiation_survives_the_clock_change_until_the_post_event_tick() {
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let city = capital(w.state(), ROME);
    let territory = w.state().cities().get(city).unwrap().territory.clone();
    let [a, b, c] = [territory[0], territory[1], territory[2]];
    w.set_fallout(a, 1);
    w.set_fallout(b, 1);
    w.set_fallout(c, 4);
    w.fire_silo(a);
    let turn = w.state().turn();
    w.begin_world_turn();
    assert_eq!(w.state().turn(), turn + 1);
    assert!(!w.state().silo_fired(a));
    assert_eq!([a, b, c].map(|p| w.state().fallout(p)), [1, 1, 4]);
    // Model the reactor event inserting radiation after the turn changed.
    let reactor = territory[3];
    w.set_fallout(reactor, 10);
    assert_eq!(w.decay_fallout(), [city]);
    assert_eq!(
        [a, b, c, reactor].map(|p| w.state().fallout(p)),
        [0, 0, 3, 9]
    );
    let saved = checkpoint(w.state());
    assert_eq!(saved.state().fallout(c), 3);
    assert_eq!(saved.state().fallout(reactor), 9);
}

#[test]
fn gentle_eruption_removes_connected_grain_through_reinforced_materials_before_recovery() {
    use c6_core::StockRng;
    use c6_rules::{Feature, GovernorPromotion};
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let city = capital(&s, ROME);
    let mut w = s.world_mut(&mut log);
    let volcano = w.state().climate().disasters.volcanoes[0].plot;
    let farm = w
        .state()
        .board()
        .geometry()
        .neighborhood(volcano, 1)
        .find(|&p| {
            w.state().board().is_passable_land(p)
                && w.state().board().owner(p).is_none()
                && w.state().board().natural_wonder(p).is_none()
        })
        .unwrap();
    w.set_turn(30);
    w.set_terrain(farm, Terrain::Plains, false);
    w.set_feature(farm, Feature::None);
    climate::coast::claim(r, &mut w, city, farm);
    w.set_resource(farm, ids.wheat);
    w.set_improvement(farm, ids.farm);
    let promotion = GovernorPromotion::ReinforcedMaterials;
    let governor = promotion.governor();
    w.edit_governors(ROME, |gov, assignments| {
        gov.earned[governor as usize] = 1 | promotion.bit();
        assignments[governor as usize] = city;
        gov.sites
            .push((governor, city, governor.turns_to_establish()));
    });
    economy::reconcile_luxury_amenities(r, &mut w);
    let wheat = |s: &GameState| {
        s.players()
            .get(ROME)
            .unwrap()
            .allocation_resources
            .iter()
            .find(|a| a.kind == ids.wheat)
            .map_or(0, |a| a.owned)
    };
    let before = wheat(w.state());
    assert!(before >= 1);
    // With one active volcano the deactivation roll precedes the event
    // draw. Remove river eligibility and target the first eruption interval.
    w.edit_climate(|c| {
        for river in &mut c.disasters.rivers {
            river.named = false;
        }
        c.disasters.volcanoes.truncate(1);
        c.disasters.volcanoes[0].named = true;
        c.disasters.volcanoes[0].active_since = Some(29);
    });
    *w.gameplay_rng() = (0..)
        .map(StockRng::from_seed)
        .find(|&rng| {
            let mut rng = rng;
            rng.below(250) != 0 && rng.below(5000) == 0
        })
        .unwrap();
    let mut sim = checkpoint(w.state());
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let mut events = Vec::new();
    climate::advance(r, &mut w, &mut events);
    let [GameEvent::Disaster(event)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(
        (event.source, event.severity, event.plot),
        (Source::Volcano, Severity::Minor, volcano)
    );
    assert_eq!(w.state().board().resource(farm), None);
    assert_eq!(w.state().board().improvement(farm), Some(ids.farm));
    assert!(!w.state().board().is_improvement_pillaged(farm));
    assert_eq!(wheat(w.state()), before - 1);
    assert_eq!(wheat(checkpoint(w.state()).state()), before - 1);
}

#[test]
fn drought_expiry_restores_farm_repairs_but_a_flood_only_allows_route_repair() {
    use crate::{BuilderAction, Command, UnitOrder};
    use c6_state::disasters::{Drought, Occurrence};
    let (r, i) = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let plot = PlotId::new(697);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    climate::coast::claim(r, &mut w, city, plot);
    w.set_improvement(plot, i.farm);
    w.damage_improvement(plot);
    w.set_route(plot, RouteTier::Railroad);
    let builder = spawn_unit(r, &mut w, ROME, i.builder, plot, None);
    let charges = w.state().units().get(builder).unwrap().charges;
    let mut event = Occurrence::new(w.state().turn(), Source::Drought, Severity::Minor, plot);
    event.end_turn += 5;
    let plots = w
        .state()
        .board()
        .geometry()
        .neighborhood(plot, 1)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    w.edit_climate(|c| {
        c.disasters.history.push(event);
        c.disasters.droughts.push(Drought {
            history: 0,
            active: true,
            plots,
        });
    });
    let repair = Command::Unit(UnitOrder::BuilderAction {
        builder,
        action: BuilderAction::RepairImprovement,
    });
    let sim = checkpoint(w.state());
    assert!(sim.validate(ROME, &repair).is_err());
    w.set_turn(event.end_turn);
    crate::disasters::advance(r, &mut w, true, &mut vec![]);
    let mut recovered = checkpoint(w.state());
    recovered.execute(ROME, repair.clone()).unwrap();
    assert!(!recovered.state().board().is_improvement_pillaged(plot));
    assert_eq!(
        recovered.state().units().get(builder).unwrap().charges,
        charges
    );
    let zone = w.state().board().lowland(plot).unwrap();
    climate::coast::apply(r, &mut w, zone.flood_phase());
    let mut sim = checkpoint(w.state());
    assert!(sim.validate(ROME, &repair).is_err());
    let mut replay = checkpoint(sim.state());
    let route = Command::Unit(UnitOrder::RepairRoute { unit: builder });
    assert_eq!(
        sim.execute(ROME, route.clone()).unwrap().events,
        replay.execute(ROME, route).unwrap().events
    );
    assert_eq!(sim.state(), replay.state());
    assert!(sim.state().board().is_improvement_pillaged(plot));
    assert!(!sim.state().board().is_route_pillaged(plot));
    let u = sim.state().units().get(builder).unwrap();
    assert!(u.movement.is_zero());
    assert_eq!(u.charges, charges);
}

#[test]
fn submerged_canal_moves_the_ship_before_changing_terrain_but_leaves_a_valid_land_unit() {
    use c6_state::StandingOrder;
    let (r, i) = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let plot = PlotId::new(697);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    climate::coast::claim(r, &mut w, city, plot);
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == c6_rules::DistrictRole::Canal)
        .unwrap()
        .kind;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District { kind, plot },
    );
    let ship = spawn_unit(r, &mut w, ROME, i.galley, plot, None);
    let warrior = spawn_unit(r, &mut w, ROME, i.warrior, plot, None);
    for id in [ship, warrior] {
        w.edit_unit(id, |u| u.standing_order = StandingOrder::Sleep);
    }
    let moves = w.state().units().get(ship).unwrap().movement;
    let zone = w.state().board().lowland(plot).unwrap();
    climate::coast::apply(r, &mut w, zone.flood_phase());
    assert_eq!(w.state().units().get(ship).unwrap().plot, plot);
    let mut sim = checkpoint(w.state());
    let mut replay = checkpoint(w.state());
    for game in [&mut sim, &mut replay] {
        climate::coast::apply(
            r,
            &mut game.state.world_mut(&mut game.deltas),
            zone.submerge_phase(),
        );
        game.runtime
            .sync_spatial(&game.rules, &game.state, &mut game.deltas);
        game.publish_sight();
        game.runtime.verify_matches_rebuild(game.state()).unwrap();
    }
    assert_eq!(sim.state(), replay.state());
    let s = sim.state();
    let ship = s.units().get(ship).unwrap();
    assert_ne!(ship.plot, plot);
    assert!(s.board().is_navigable_water(ship.plot) || s.city_at_plot(ship.plot).is_some());
    assert_eq!(
        (ship.movement, ship.standing_order),
        (moves, StandingOrder::Sleep)
    );
    let warrior = s.units().get(warrior).unwrap();
    assert_eq!(
        (warrior.plot, warrior.standing_order),
        (plot, StandingOrder::Sleep)
    );
    assert!(s.board().is_submerged(plot));
}
mod boundary;
