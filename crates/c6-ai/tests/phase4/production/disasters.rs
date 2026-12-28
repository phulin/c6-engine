use super::*;
use c6_core::{Direction, NaturalWonderKind, StockRng, Yields};
use c6_rules::{
    DistrictRole, Feature, Leader,
    disasters::{EVENTS, Intensity, Severity, Source},
};
use c6_state::{ProductionOrder, disasters::Occurrence};

fn prepared<T>(configure: impl FnOnce(&mut WorldMut<'_>, CityId) -> T) -> (Simulator, T) {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, B, 17);
        for (id, owner) in [(city, A), (other, B)] {
            w.edit_city(id, |c| {
                c.population = 3;
                c.queue.push(ProductionOrder {
                    item: Train(ids.warrior),
                    cost: 100_000,
                    progress: 0,
                    fraction: 0,
                });
            });
            let mut p = w.player_mut(owner).unwrap();
            p.set_current_tech(Some(ids.rocketry));
            p.set_current_civic(Some(r.civics.last().unwrap().kind));
        }
        configure(w, city)
    })
}

fn floodplain(w: &mut WorldMut<'_>, x: u32) {
    w.set_river(plot(x), Direction::East);
    w.set_floodplain(plot(x), 1, Direction::East.bit());
    w.set_feature(plot(x), Feature::Floodplains);
    w.discover_hazards(plot(x));
}

// Select a deterministic stream for a weighted interval. Only the round
// hook gets to choose and apply the event, including after reload.
fn roll_round(sim: &mut Simulator, accept: impl Fn(&mut StockRng) -> bool) -> Option<Occurrence> {
    sim.execute(A, Command::EndTurn).unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    *state.world_mut(&mut log).gameplay_rng() = (1..100000)
        .map(StockRng::from_seed)
        .find(|r| accept(&mut r.clone()))
        .unwrap();
    let before = serde_json::to_vec(&state).unwrap();
    *sim = Simulator::from_snapshot(serde_json::from_slice(&before).unwrap())
        .with_runtime_verification(true);
    let report = sim.execute(B, Command::EndTurn).unwrap();
    let saved = serde_json::to_vec(sim.state()).unwrap();
    let restored: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.climate(), sim.state().climate());
    report.events.into_iter().find_map(|v| {
        if let GameEvent::Disaster(d) = v {
            Some(d)
        } else {
            None
        }
    })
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
    let (r, ids) = stock_rules();
    let (mut sim, _) = prepared(|w, _| {
        floodplain(w, 3);
        w.set_improvement(plot(3), ids.farm);
    });
    assert!(sim.state().climate().disasters.river(1).unwrap().named);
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
        economy::plot_yields(r, sim.state(), plot(3), Some(A)).food,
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
    let (r, ids) = stock_rules();
    let (mut sim, _) = prepared(|w, city| {
        floodplain(w, 1);
        floodplain(w, 3);
        w.complete_wonder(
            r.wonders.iter().find(|k| k.prevents_floods).unwrap().kind,
            city,
            plot(1),
        );
        w.set_improvement(plot(3), ids.farm);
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
            .contains(&(A, c6_state::MomentKey::RiverFloodPrevented))
    );
    assert_eq!(d.fertility_added, 1);
    assert!(!sim.state().board().is_improvement_pillaged(plot(3)));
    assert_eq!(
        sim.state().climate().disasters.fertility(plot(3)),
        Yields::ZERO
    );
    assert_eq!(
        economy::plot_yields(r, sim.state(), plot(3), Some(A)).faith,
        100
    );
}

#[test]
fn dam_stops_damage_until_breached_and_egypt_can_avoid_floods_independently() {
    let (r, ids) = stock_rules();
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
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind,
                    plot: plot(1),
                },
            );
            let id = w.state().board().district(plot(1)).unwrap();
            w.edit_district(id, |d| d.pillaged = breached);
            if egypt {
                w.player_mut(A).unwrap().set_leader(Some(Leader::Cleopatra));
            }
            w.set_improvement(plot(3), ids.farm);
            w.edit_climate(|c| c.phase = 4);
        });
        let d = roll_round(&mut sim, |rng| rng.below(2000) < 26).unwrap();
        assert_eq!(d.mitigated, !breached);
        assert_eq!(
            sim.state()
                .history()
                .contains(&(A, c6_state::MomentKey::RiverFloodPrevented)),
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
    let (r, ids) = stock_rules();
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
        w.set_resource(plot(3), ids.wheat);
        w.set_resource(plot(5), ids.iron);
        (
            spawn(w, A, ids.warrior, 3),
            spawn(w, A, ids.builder, 3),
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
    assert_eq!(sim.state().board().resource(plot(5)), Some(ids.iron));
    assert_eq!(Feature::VolcanicSoil.yield_delta(), Yields::ZERO);
    assert!(d.fertility_added > 0);
}

#[test]
fn only_discovered_ordinary_volcanoes_activate_then_erupt() {
    let (mut sim, _) = prepared(|w, _| {
        spawn(w, A, stock_rules().1.warrior, 2);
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
    assert_eq!(view.eruption_at(plot(3)), Some((Severity::Minor, 1)));
    assert_eq!(view.eruption_at(plot(2)), Some((Severity::Minor, 1)));
    assert_eq!(view.eruption_at(plot(10)), None);
    assert!(!v[1].named);
    assert_eq!(v[1].active_since, None);
}

#[test]
fn reinforced_materials_protects_structures_only_during_major_floods() {
    let (r, ids) = stock_rules();
    for protected in [false, true] {
        let (mut sim, (city, unit)) = prepared(|w, city| {
            floodplain(w, 2);
            floodplain(w, 3);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind: ids.campus,
                    plot: plot(3),
                },
            );
            w.add_city_building(city, ids.library);
            w.edit_city(city, |city| {
                city.building_plots.push((ids.library, plot(3)));
                city.outer_hp = 100;
                city.outer_max_hp = 100;
            });
            if protected {
                let promotion = c6_rules::GovernorPromotion::ReinforcedMaterials;
                let g = promotion.governor();
                w.edit_governors(A, |gov, assignments| {
                    gov.earned[g as usize] = 1 | promotion.bit();
                    assignments[g as usize] = city;
                    gov.sites.push((g, city, g.turns_to_establish()));
                });
            }
            (city, spawn(w, A, ids.warrior, 3))
        });
        let d = roll_round(&mut sim, |rng| (26..45).contains(&rng.below(2000))).unwrap();
        assert_eq!(d.severity, Severity::Major);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            c.pillaged_buildings.contains(ids.library.index()),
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
    use c6_state::climate::{Consumption, Fuel, MapSize};
    let (r, ids) = stock_rules();
    let (mut sim, _) = prepared(|w, _| {
        let k = r
            .natural_wonders
            .iter()
            .position(|k| k.eruption == Some(Source::Kilimanjaro))
            .unwrap();
        w.set_terrain(plot(4), Terrain::Plains, false);
        w.set_natural_wonder(plot(4), NaturalWonderKind::new(k as u16));
        w.set_feature(plot(4), Feature::Volcano);
        w.edit_climate(|c| {
            c.map_size = Some(MapSize::Duel);
            c.account_mut(A).fuels.push(Fuel {
                resource: ids.coal,
                total: Consumption {
                    raw_q8: 256000,
                    weighted_q8: 256000,
                },
                turn: Default::default(),
            });
        });
    });
    assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) < 52), None);
    assert_eq!(sim.state().climate().phase, 1);
    let history = &sim.state().climate().disasters.history;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].source, Source::SeaLevel);
    assert_eq!(history[0].severity, Severity::Phase(1));
}

#[path = "weather.rs"]
mod weather;

#[test]
fn major_flood_damages_fort_walls_built_after_the_district() {
    let (r, ids) = stock_rules();
    let (mut sim, fort) = prepared(|w, city| {
        floodplain(w, 2);
        floodplain(w, 3);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            District {
                kind: ids.encampment,
                plot: plot(3),
            },
        );
        let fort = w.state().board().district(plot(3)).unwrap();
        w.add_city_building(city, ids.ancient_walls);
        w.edit_city(city, |c| {
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        fort
    });
    let d = roll_round(&mut sim, |rng| (26..45).contains(&rng.below(2000))).unwrap();
    assert_eq!(d.severity, Severity::Major);
    let d = sim.state().districts().get(fort).unwrap();
    assert_eq!(d.outer_max_hp, 100);
    assert!((51..=70).contains(&d.outer_hp));
    assert!((51..=70).contains(&d.hp));
}

#[path = "reactors.rs"]
mod reactors;

#[test]
fn paired_volcano_registers_once_and_applies_damage_on_both_rims() {
    let (r, ids) = stock_rules();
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
        [6, 9].map(|x| spawn(w, A, ids.warrior, x))
    });
    assert_eq!(sim.state().climate().disasters.volcanoes.len(), 1);
    let d = roll_round(&mut sim, |rng| rng.below(2000) == 0).unwrap();
    assert_eq!(
        (d.source, d.plot, d.severity),
        (Source::Eyjafjallajokull, plot(7), Severity::Major)
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    for x in [7, 8] {
        assert_eq!(view.volcano_active(plot(x)), Some(true));
        assert_eq!(view.eruption_at(plot(x)), Some((Severity::Major, 2)));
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
    let (_, ids) = stock_rules();
    let (mut sim, (warrior, builder, missionary)) = prepared(|w, _| {
        w.set_feature(plot(3), Feature::Woods);
        w.set_improvement(plot(3), ids.farm);
        (
            spawn(w, A, ids.warrior, 3),
            spawn(w, A, ids.builder, 3),
            spawn(w, A, ids.missionary, 3),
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
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .fire_started(plot(3)),
        Some(2)
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .fire_started(plot(3)),
        None
    );
}

#[test]
fn meteor_on_unowned_soil_is_visible_and_claimed_on_move_after_reload() {
    let (_, ids) = stock_rules();
    let target = plot(4);
    let (mut sim, unit) = prepared(|w, _| {
        for i in 0..192 {
            let q = PlotId::new(i);
            if q != target && w.state().board().owner(q).is_none() {
                w.set_terrain(q, Terrain::Tundra, false)
            }
        }
        spawn(w, A, ids.scout, 3)
    });
    let e = roll_round(&mut sim, |rng| (31..33).contains(&rng.below(2000))).unwrap();
    assert_eq!((e.source, e.plot), (Source::MeteorShower, target));
    let saved = serde_json::to_vec(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap())
        .with_runtime_verification(true);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.is_visible_meteor(target) && view.is_visible_goody(target));
    assert!(!view.is_visible_village(target));
    assert!(
        !PlayerView::from_simulator(&sim, B)
            .unwrap()
            .is_visible_meteor(target)
    );
    let result = sim
        .execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: target }),
        )
        .unwrap();
    assert!(
        result
            .events
            .iter()
            .any(|e| matches!(e,GameEvent::MeteorClaimed{player:A,plot}if *plot==target))
    );
    assert!(
        !result
            .events
            .iter()
            .any(|e| matches!(e, GameEvent::VillageClaimed { .. }))
    );
    assert!(!sim.state().board().has_goody(target));
    assert!(
        sim.state()
            .units()
            .iter()
            .any(|(_, u)| u.kind == ids.heavy_chariot && u.owner == A)
    );
}
