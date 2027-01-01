use super::*;
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind, UnitKind};
use c6_core::{Direction, NaturalWonderKind, StockRng, Yields};
use c6_rules::{
    DistrictRole, Feature, Leader,
    disasters::{EVENTS, Intensity, Severity, Source},
};
use c6_sim::state::{ProductionOrder, disasters::Occurrence};

fn prepared<T>(configure: impl FnOnce(&mut WorldMut<'_>, CityId) -> T) -> (Simulator, T) {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, B, 17);
        for (id, owner) in [(city, A), (other, B)] {
            w.set_city_population(id, 3);
            w.append_city_order(
                id,
                ProductionOrder {
                    item: Train(UnitKind::Warrior),
                    cost: 100_000,
                    progress: 0,
                    fraction: 0,
                },
            );
            w.set_current_tech(owner, Some(c6_core::TechKind::Rocketry));
            w.set_current_civic(owner, Some(r.civics.last().unwrap().kind));
        }
        configure(w, city)
    })
}

fn floodplain(w: &mut WorldMut<'_>, x: u32) {
    w.set_river(plot(x), Direction::East);
    w.set_floodplain(plot(x), 1, Direction::East.bit());
    w.set_feature(plot(x), Feature::Floodplains);
    w.discover_hazards(A, plot(x));
}

// Select a deterministic stream for a weighted interval. Only the round
// hook gets to choose and apply the event, including after reload.
fn roll_round(sim: &mut Simulator, accept: impl Fn(&mut StockRng) -> bool) -> Option<Occurrence> {
    sim.execute(A, Command::EndTurn).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state.world_mut(&mut context).set_gameplay_rng(
        (1..100000)
            .map(StockRng::from_seed)
            .find(|r| accept(&mut r.clone()))
            .unwrap(),
    );
    let before = serde_json::to_vec(&state).unwrap();
    let start = state.climate().disasters.history.len();
    *sim = Simulator::from_snapshot(serde_json::from_slice(&before).unwrap());
    sim.execute(B, Command::EndTurn).unwrap();
    let saved = serde_json::to_vec(sim.state()).unwrap();
    let restored: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.climate(), sim.state().climate());
    sim.state().climate().disasters.history[start..]
        .iter()
        .find(|d| d.plot.is_some())
        .copied()
}

#[test]
fn first_time_and_temperature_weights_round_in_stock_order() {
    assert_eq!(EVENTS[2].weight(Intensity::Moderate, true, 0.0), 26);
    assert_eq!(EVENTS[3].weight(Intensity::Moderate, true, 1.5), 24);
    assert_eq!(EVENTS[3].weight(Intensity::Moderate, false, 1.5), 19);
    assert_eq!(EVENTS[4].weight(Intensity::Minimal, true, 3.0), 0);
    assert_eq!(EVENTS[10].weight(Intensity::Hyperreal, true, 3.0), 78);
}

#[test]
fn named_river_rolls_before_fertility_and_before_the_no_event_interval() {
    let (mut sim, _) = prepared(|w, _| {
        floodplain(w, 3);
        w.set_improvement(plot(3), ImprovementKind::Farm);
    });
    assert!(
        sim.state()
            .climate()
            .disasters
            .river(1)
            .unwrap()
            .name
            .is_named()
    );
    let d = roll_round(&mut sim, |rng| {
        if rng.below(2000) >= 26 {
            return false;
        }
        // Improvement, building, desert fertility, then grassland fertility.
        for _ in 0..3 {
            rng.below(100);
        }
        rng.below(100) < 15
    })
    .unwrap();
    assert_eq!(
        (d.turn, d.source, d.severity, d.river),
        (2, Source::River, Severity::Minor, Some(1))
    );
    assert!(!d.mitigated);
    assert_eq!(d.fertility_added, 1);
    assert!(sim.state().board().is_improvement_pillaged(plot(3)));
    assert_eq!(
        economy::plot_yields(sim.state(), plot(3), Some(A)).food,
        300
    );
    assert_eq!(
        sim.state().climate().disasters.river(1).unwrap().floods,
        [1, 0, 0]
    );
    // The second draw has 20+19+13 points for floods plus 31 for weather and 6 for fires and meteor showers.
    assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) == 89), None);
    assert_eq!(sim.state().climate().disasters.history.len(), 1);
}

#[test]
fn great_bath_tracks_flood_history_and_protects_at_half_fertility() {
    let r = stock_rules();
    for damaged in [false, true] {
        let (mut sim, _) = prepared(|w, city| {
            floodplain(w, 1);
            floodplain(w, 3);
            w.complete_wonder(
                r.wonders.iter().find(|k| k.prevents_floods).unwrap().kind,
                city,
                plot(1),
            );
            w.set_wonder_pillaged(plot(1), damaged);
            w.set_improvement(plot(3), ImprovementKind::Farm);
        });
        let d = roll_round(&mut sim, |rng| {
            if rng.below(2000) >= 26 {
                return false;
            }
            rng.below(100);
            rng.below(100);
            rng.below(100) < 7 && (7..15).contains(&rng.below(100))
        })
        .unwrap();
        assert!(d.mitigated);
        assert!(
            sim.state()
                .history()
                .contains(&(A, c6_sim::state::MomentKey::RiverFloodPrevented))
        );
        assert_eq!(d.fertility_added, 1);
        assert!(!sim.state().board().is_improvement_pillaged(plot(3)));
        assert_eq!(
            sim.state().climate().disasters.fertility(plot(3)),
            Yields::ZERO
        );
        assert_eq!(
            economy::plot_yields(sim.state(), plot(3), Some(A)).faith,
            if damaged { 0 } else { 100 }
        );
        // The opposite floodplain lies two tiles from the wonder.
        sim.world_mut().set_wonder_pillaged(plot(1), !damaged);
        assert_eq!(
            economy::plot_yields(sim.state(), plot(3), Some(A)).faith,
            if damaged { 100 } else { 0 }
        );
    }
}

#[test]
fn dam_stops_damage_until_breached_and_egypt_can_avoid_floods_independently() {
    let r = stock_rules();
    for (breached, egypt) in [(false, false), (true, false), (true, true)] {
        let (mut sim, _) = prepared(|w, city| {
            floodplain(w, 1);
            floodplain(w, 3);
            let kind = r
                .districts
                .iter()
                .find(|d| d.role == DistrictRole::Dam)
                .unwrap()
                .kind;
            economy::complete_item(
                w,
                city,
                District {
                    kind,
                    plot: plot(1),
                },
            );
            let id = w.state().board().district(plot(1)).unwrap();
            w.set_district_pillaged(id, breached);
            if egypt {
                w.set_leader(A, Some(Leader::Cleopatra));
            }
            w.set_improvement(plot(3), ImprovementKind::Farm);
            w.set_climate_phase(4);
        });
        let d = roll_round(&mut sim, |rng| rng.below(2000) < 26).unwrap();
        assert_eq!(d.mitigated, !breached);
        assert_eq!(
            sim.state()
                .history()
                .contains(&(A, c6_sim::state::MomentKey::RiverFloodPrevented)),
            !breached
        );
        assert_eq!(d.fertility_added, 0);
        assert_eq!(
            sim.state().board().is_improvement_pillaged(plot(3)),
            breached && !egypt
        );
    }
}

#[test]
fn vesuvius_strikes_units_and_population_and_removes_only_bonus_resources() {
    let r = stock_rules();
    let (mut sim, (warrior, builder, city)) = prepared(|w, city| {
        let k = r
            .natural_wonders
            .iter()
            .position(|k| k.eruption == Some(Source::Vesuvius))
            .unwrap();
        w.set_terrain(plot(4), Terrain::Plains, false);
        w.set_natural_wonder(plot(4), NaturalWonderKind::new(k as u16));
        w.set_feature(plot(4), Feature::Volcano);
        w.set_feature(plot(3), Feature::Woods);
        w.set_resource(plot(3), ResourceKind::Wheat);
        w.set_resource(plot(5), ResourceKind::Iron);
        (
            spawn(w, A, UnitKind::Warrior, 3),
            spawn(w, A, UnitKind::Builder, 3),
            city,
        )
    });
    let d = roll_round(&mut sim, |rng| rng.below(2000) < 91).unwrap();
    assert_eq!(
        (d.source, d.severity),
        (Source::Vesuvius, Severity::Extreme)
    );
    assert_eq!(d.population_lost, 1);
    assert_eq!(d.units_lost, 1);
    assert_eq!(sim.state().cities().get(city).unwrap().population, 2);
    assert!(sim.state().units().get(builder).is_none());
    assert!((11..=30).contains(&sim.state().units().get(warrior).unwrap().hp));
    assert_eq!(sim.state().board().resource(plot(3)), None);
    assert_eq!(
        sim.state().board().resource(plot(5)),
        Some(ResourceKind::Iron)
    );
    assert_eq!(Feature::VolcanicSoil.yield_delta(), Yields::ZERO);
    assert!(d.fertility_added > 0);
}

#[test]
fn clearing_a_volcano_keeps_its_registered_source_across_restore() {
    let (sim, ()) = prepared(|w, _| {
        w.set_feature(plot(7), Feature::Volcano);
        w.set_feature(plot(7), Feature::None);
    });
    let restored = Simulator::from_snapshot(sim.snapshot());
    assert_eq!(restored.state().board().feature(plot(7)), Feature::None);
    assert_eq!(restored.state().volcano_at(plot(7)).unwrap().plot, plot(7));
    assert!(restored.state().volcano_at(plot(8)).is_none());
}

#[test]
fn only_discovered_ordinary_volcanoes_activate_then_erupt() {
    let (mut sim, _) = prepared(|w, _| {
        spawn(w, A, UnitKind::Warrior, 2);
        for x in [3, 10] {
            w.set_terrain(plot(x), Terrain::Mountain, false);
            w.set_feature(plot(x), Feature::Volcano);
        }
    });
    let d = roll_round(&mut sim, |rng| {
        if rng.below(50) != 0 {
            return false;
        }
        rng.draw_index(1);
        rng.below(2000) < 52
    })
    .unwrap();
    assert_eq!(
        (d.source, d.plot, d.severity),
        (Source::Volcano, plot(3), Severity::Minor)
    );
    let v = &sim.state().climate().disasters.volcanoes;
    assert_eq!(v[0].active_since, Some(2));
    assert_eq!(v[0].eruptions, [1, 0, 0]);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.is_visible(plot(3))
            .then(|| sim.state().eruption_at(plot(3)))
            .flatten(),
        Some((Severity::Minor, 1))
    );
    assert_eq!(
        view.is_visible(plot(2))
            .then(|| sim.state().eruption_at(plot(2)))
            .flatten(),
        Some((Severity::Minor, 1))
    );
    assert_eq!(
        view.is_visible(plot(10))
            .then(|| sim.state().eruption_at(plot(10)))
            .flatten(),
        None
    );
    assert!(!v[1].name.is_named());
    assert_eq!(v[1].active_since, None);
}

#[test]
fn reinforced_materials_protects_structures_only_during_major_floods() {
    for protected in [false, true] {
        let (mut sim, (city, unit)) = prepared(|w, city| {
            floodplain(w, 2);
            floodplain(w, 3);
            economy::complete_item(
                w,
                city,
                District {
                    kind: DistrictKind::Campus,
                    plot: plot(3),
                },
            );
            w.add_city_building(city, BuildingKind::Library);
            w.add_city_building_plot(city, BuildingKind::Library, plot(3));
            w.set_city_outer_hp(city, 100);
            w.set_city_outer_max_hp(city, 100);
            if protected {
                let promotion = c6_rules::GovernorPromotion::ReinforcedMaterials;
                let g = promotion.governor();
                w.set_governor_earned(A, g, 1 | promotion.bit());
                w.set_governor_assignment(A, g, city);
                w.add_governor_site(A, g, city, g.turns_to_establish());
            }
            (city, spawn(w, A, UnitKind::Warrior, 3))
        });
        let d = roll_round(&mut sim, |rng| (26..45).contains(&rng.below(2000))).unwrap();
        assert_eq!(d.severity, Severity::Major);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            c.pillaged_buildings.contains(BuildingKind::Library.index()),
            !protected
        );
        assert!((51..=70).contains(&sim.state().units().get(unit).unwrap().hp));
        if protected {
            assert_eq!((c.hp, c.outer_hp), (200, 100));
        } else {
            assert!((151..=170).contains(&c.hp));
            assert!((51..=70).contains(&c.outer_hp));
        }
    }
}

#[test]
fn sea_level_overrides_an_eligible_natural_wonder_eruption() {
    use c6_sim::state::climate::{Consumption, Fuel, MapSize};
    let r = stock_rules();
    let (mut sim, _) = prepared(|w, _| {
        let k = r
            .natural_wonders
            .iter()
            .position(|k| k.eruption == Some(Source::Kilimanjaro))
            .unwrap();
        w.set_terrain(plot(4), Terrain::Plains, false);
        w.set_natural_wonder(plot(4), NaturalWonderKind::new(k as u16));
        w.set_feature(plot(4), Feature::Volcano);
        w.set_climate_map_size(Some(MapSize::Duel));
        w.add_carbon_fuel(
            A,
            Fuel {
                resource: ResourceKind::Coal,
                total: Consumption {
                    raw_q8: 256000,
                    weighted_q8: 256000,
                },
                turn: Default::default(),
            },
        );
    });
    assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) < 52), None);
    assert_eq!(sim.state().climate().phase, 1);
    let history = &sim.state().climate().disasters.history;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].source, Source::SeaLevel);
    assert_eq!(history[0].severity, Severity::Phase(1));
}

mod weather;

#[test]
fn major_flood_damages_fort_walls_built_after_the_district() {
    let (mut sim, fort) = prepared(|w, city| {
        floodplain(w, 2);
        floodplain(w, 3);
        economy::complete_item(
            w,
            city,
            District {
                kind: DistrictKind::Encampment,
                plot: plot(3),
            },
        );
        let fort = w.state().board().district(plot(3)).unwrap();
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.set_city_outer_hp(city, 100);
        w.set_city_outer_max_hp(city, 100);
        fort
    });
    let d = roll_round(&mut sim, |rng| (26..45).contains(&rng.below(2000))).unwrap();
    assert_eq!(d.severity, Severity::Major);
    let d = sim.state().districts().get(fort).unwrap();
    assert_eq!(d.outer_max_hp, 100);
    assert!((51..=70).contains(&d.outer_hp));
    assert!((51..=70).contains(&d.hp));
}

mod reactors;

#[test]
fn paired_volcano_registers_once_and_applies_damage_on_both_rims() {
    let r = stock_rules();
    let (mut sim, units) = prepared(|w, _| {
        let k = r
            .natural_wonders
            .iter()
            .position(|k| k.eruption == Some(Source::Eyjafjallajokull))
            .unwrap();
        for x in [7, 8] {
            w.set_terrain(plot(x), Terrain::Tundra, false);
            w.set_natural_wonder(plot(x), NaturalWonderKind::new(k as u16));
            w.set_feature(plot(x), Feature::Volcano);
        }
        [6, 9].map(|x| spawn(w, A, UnitKind::Warrior, x))
    });
    assert_eq!(sim.state().climate().disasters.volcanoes.len(), 1);
    let d = roll_round(&mut sim, |rng| rng.below(2000) == 0).unwrap();
    assert_eq!(
        (d.source, d.plot, d.severity),
        (Source::Eyjafjallajokull, plot(7), Severity::Major)
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    for x in [7, 8] {
        assert_eq!(
            view.is_visible(plot(x))
                .then(|| sim.state().eruption_at(plot(x)))
                .flatten(),
            Some((Severity::Major, 2))
        );
    }
    for u in units {
        assert!((40..=60).contains(&sim.state().units().get(u).unwrap().hp));
    }
    assert_eq!(
        sim.state().climate().disasters.volcanoes[0].eruptions,
        [0, 1, 0]
    );
    assert!(d.fertility_added > 0);
}

#[test]
fn forest_fire_hits_primary_layer_and_only_reports_visible_ignition() {
    let (mut sim, (warrior, builder, missionary)) = prepared(|w, _| {
        w.set_feature(plot(3), Feature::Woods);
        w.set_improvement(plot(3), ImprovementKind::Farm);
        (
            spawn(w, A, UnitKind::Warrior, 3),
            spawn(w, A, UnitKind::Builder, 3),
            spawn(w, A, UnitKind::Missionary, 3),
        )
    });
    let e = roll_round(&mut sim, |rng| (35..37).contains(&rng.below(2000))).unwrap();
    assert_eq!(
        (e.source, e.plot, e.end_turn, e.spread),
        (Source::ForestFire, plot(3), 11, false)
    );
    assert_eq!(sim.state().board().feature(plot(3)), Feature::BurningWoods);
    assert!(sim.state().board().is_improvement_pillaged(plot(3)));
    assert!(sim.state().units().get(builder).is_none());
    assert!(sim.state().units().get(warrior).is_none_or(|u| u.hp <= 50));
    assert_eq!(sim.state().units().get(missionary).unwrap().hp, 100);
}

#[test]
fn meteor_on_unowned_soil_is_visible_and_claimed_on_move_after_reload() {
    let target = plot(4);
    let (mut sim, unit) = prepared(|w, _| {
        for i in 0..192 {
            let q = PlotId::new(i);
            if q != target && w.state().board().owner(q).is_none() {
                w.set_terrain(q, Terrain::Tundra, false)
            }
        }
        spawn(w, A, UnitKind::Scout, 3)
    });
    let e = roll_round(&mut sim, |rng| (31..33).contains(&rng.below(2000))).unwrap();
    assert_eq!((e.source, e.plot), (Source::MeteorShower, target));
    let saved = serde_json::to_vec(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        view.is_visible(target)
            && sim.state().board().has_meteor(target)
            && view.is_visible_goody(target)
    );
    assert!(!view.is_visible_village(target));
    assert!(
        !PlayerView::from_simulator(&sim, B)
            .unwrap()
            .is_visible(target)
            && sim.state().board().has_meteor(target)
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: target }),
    )
    .unwrap();

    assert!(!sim.state().board().has_goody(target));
    assert!(
        sim.state()
            .units()
            .iter()
            .any(|(_, u)| u.kind == UnitKind::HeavyChariot && u.owner == A)
    );
}
