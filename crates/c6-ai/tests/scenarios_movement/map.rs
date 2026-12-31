use super::*;
use c6_core::EntityId;
use c6_rules::Feature;
use c6_sim::{MapProfile, MatchConfig};

#[test]
fn stock_landscapes_are_seeded_and_spread_settlers_across_fertile_land() {
    let mut samples = Vec::new();
    for (profile, count, wonders, map_seed) in [
        (MapProfile::DuelPangaea, 2, 2, 1),
        (MapProfile::DuelPangaea, 2, 2, 2),
        (MapProfile::DuelPangaea, 2, 2, 3),
        (MapProfile::DuelPangaea, 2, 2, 4),
        (MapProfile::StandardContinents, 6, 5, 1),
    ] {
        let config = MatchConfig {
            profile,
            game: c6_sim::GameSettings {
                map_seed,
                ..Default::default()
            },
            roster: c6_sim::Roster {
                major_players: count,
                city_states: count,
                ..Default::default()
            },
            ..Default::default()
        };
        let sim = Simulator::new_stock(config).unwrap();
        let state = sim.state();
        assert_eq!(state, Simulator::new_stock(config).unwrap().state());
        let b = state.board();
        let all = (0..b.plot_count()).map(PlotId::from_index);
        let mut footprints = vec![0usize; sim.rules().natural_wonders.len()];
        for p in all.clone() {
            if let Some(kind) = b.natural_wonder(p) {
                footprints[kind.index()] += 1;
            }
        }
        assert_eq!(footprints.iter().filter(|&&n| n > 0).count(), wonders);
        for (n, def) in footprints.into_iter().zip(&sim.rules().natural_wonders) {
            assert!(
                n == 0 || n == def.site.shape.tiles(),
                "incomplete {}",
                def.name
            );
        }
        let features = [
            Feature::Floodplains,
            Feature::Lake,
            Feature::Oasis,
            Feature::Volcano,
            Feature::Reef,
            Feature::GeothermalFissure,
        ]
        .map(|f| all.clone().filter(|&p| b.feature(p) == f).count());
        let rivers = all.clone().filter(|&p| b.has_any_river(p)).count();
        let cliffs = all
            .clone()
            .filter(|&p| {
                !b.terrain(p).is_water()
                    && c6_core::Direction::ALL
                        .into_iter()
                        .any(|d| b.has_cliff_edge(p, d))
            })
            .count();
        samples.push((features, rivers, cliffs));
        for lake in all.filter(|&p| b.feature(p) == Feature::Lake) {
            assert!(b.terrain(lake).is_water());
            for p in b
                .geometry()
                .neighbors_raw(lake)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if b.is_passable_land(p) {
                    assert!(b.has_fresh_water(p));
                }
            }
        }
        let starts: Vec<_> = state
            .units()
            .iter()
            .filter(|(_, u)| u.kind == c6_core::UnitKind::Settler)
            .map(|(_, u)| u.plot)
            .collect();
        assert_eq!(starts.len(), count as usize * 2);
        for (i, &p) in starts.iter().enumerate() {
            assert!(b.is_passable_land(p));
            assert!(
                starts[..i]
                    .iter()
                    .all(|&q| b.geometry().distance(p, q) >= 4)
            );
        }
        if count == 6 {
            // The major regions are visited in reverse fertility order.
            // All four named continents receive at least one major.
            let continents: Vec<_> = starts[..count as usize]
                .iter()
                .map(|&p| b.continent(p))
                .collect();
            assert_eq!(continents, [18, 36, 36, 36, 30, 33]);
        }
    }
    // Features in the order above, distinct riverbank plots, and land
    // plots with a cliff. Every map retains its original seed.
    assert_eq!(
        samples,
        [
            ([38, 3, 0, 2, 12, 2], 109, 17),
            ([38, 6, 0, 2, 9, 3], 123, 31),
            ([38, 15, 0, 2, 16, 2], 72, 28),
            ([36, 12, 0, 2, 15, 2], 100, 31),
            ([60, 26, 2, 11, 48, 6], 350, 79)
        ]
    );
}

#[test]
fn board_reads_legacy_dense_columns_and_rejects_bad_terrain_codes() {
    let sim = Simulator::new_stock(MatchConfig::default()).unwrap();
    let b = sim.state().board();
    let mut data = serde_json::to_value(b).unwrap();
    let all = (0..b.plot_count()).map(PlotId::from_index);
    assert_eq!(serde_json::from_value::<Board>(data.clone()).unwrap(), *b);
    data["terrain"][0] = serde_json::json!(255);
    assert!(serde_json::from_value::<Board>(data.clone()).is_err());
    data["terrain"] = serde_json::json!(all.clone().map(|p| b.terrain(p)).collect::<Vec<_>>());
    data["route"] = serde_json::json!(all.clone().map(|p| b.route(p)).collect::<Vec<_>>());
    data["feature"] = serde_json::json!(all.map(|p| b.feature(p)).collect::<Vec<_>>());
    assert_eq!(serde_json::from_value::<Board>(data).unwrap(), *b);
}

#[test]
fn native_map_stream_starts_at_the_configured_low_word_and_survives_both_save_formats() {
    use c6_core::StockRng;
    let make = |map_seed| {
        Simulator::new_stock(MatchConfig {
            game: c6_sim::GameSettings {
                map_seed,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap()
    };
    let sim = make(42);
    let state = sim.state();
    let wide = make((1u64 << 32) + 42);
    assert_eq!(wide.state().board(), state.board());
    assert_eq!(wide.state().rng(), state.rng());
    assert_eq!(wide.state().map_seed(), (1u64 << 32) + 42);
    let map = state.rng().map;
    let mut oracle = StockRng::from_seed(42);
    assert!(map.call_count() >= state.board().plot_count() as u32);
    for _ in 0..map.call_count() {
        oracle.below(100);
    }
    assert_eq!(map, oracle);
    let json = serde_json::to_vec(state).unwrap();
    let bytes = bincode::serialize(state).unwrap();
    let expected = oracle.below(192);
    for mut copy in [
        serde_json::from_slice::<GameState>(&json).unwrap(),
        bincode::deserialize(&bytes).unwrap(),
    ] {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = copy.world_mut(&mut context);
        assert_eq!(w.draw_map(192), expected);
        assert_eq!(copy.rng().gameplay, state.rng().gameplay);
        assert_eq!(copy.rng().policy, state.rng().policy);
    }
}

#[test]
fn stock_map_sizes_and_scripts_select_gameplay_rows_and_lobby_defaults_independently() {
    use c6_sim::{MapScript::*, MapSettings, MapSize::*};
    for (size, width, height, majors, minors, wonders, plates, continents) in [
        (Duel, 44, 26, 2, 3, 2, 3, 1),
        (Tiny, 60, 38, 4, 6, 3, 3, 2),
        (Small, 74, 46, 6, 9, 4, 4, 3),
        (Standard, 84, 54, 8, 12, 5, 4, 4),
        (Large, 96, 60, 10, 15, 6, 5, 5),
        (Huge, 106, 66, 12, 18, 7, 5, 6),
    ] {
        let row = MapSettings::stock(size);
        assert_eq!(
            (row.natural_wonders, row.plate_value, row.continents),
            (wonders, plates, continents)
        );
        for script in [
            Pangaea,
            Continents,
            Fractal,
            SplinteredFractal,
            SmallContinents,
            IslandPlates,
        ] {
            let config = MatchConfig::stock(size, script);
            assert_eq!(config.profile.stock_selection(), Some((size, script)));
            assert_eq!(config.profile.dimensions(), (width, height, true));
            assert_eq!(
                (config.roster.major_players, config.roster.city_states),
                (majors, minors)
            );
            let sim = Simulator::new_stock(config).unwrap();
            let state = sim.state();
            assert_eq!(state.climate().map_size, Some(size));
            assert_eq!(
                state.board().plot_count(),
                usize::from(width) * usize::from(height)
            );
            for (kind, count) in [(PlayerKind::Major, majors), (PlayerKind::CityState, minors)] {
                let starts: Vec<_> = state
                    .players()
                    .iter()
                    .filter(|(_, p)| p.kind == kind)
                    .map(|(_, p)| p.start_plot)
                    .collect();
                assert_eq!(
                    starts.len(),
                    usize::from(count),
                    "{size:?} {script:?} {kind:?}"
                );
                assert!(
                    starts.iter().all(Option::is_some),
                    "{size:?} {script:?} {kind:?}"
                );
            }
        }
    }
    let standard = MatchConfig::for_profile(MapProfile::StandardContinents);
    assert_eq!(
        (standard.roster.major_players, standard.roster.city_states),
        (8, 12)
    );
}

#[test]
fn overriding_dimensions_preserves_the_selected_size_and_explicit_seats() {
    use c6_sim::{MapScript, MapSize};
    let cfg = MatchConfig::stock(MapSize::Duel, MapScript::Continents);
    let profile = cfg.profile.with_dimensions(60, 38, false);
    let sim = Simulator::new_stock(MatchConfig {
        profile,
        roster: c6_sim::Roster {
            major_players: 3,
            city_states: 1,
            ..cfg.roster
        },
        ..cfg
    })
    .unwrap();
    let b = sim.state().board();
    assert_eq!(
        (
            b.geometry().width(),
            b.geometry().height(),
            b.geometry().wrap_x()
        ),
        (60, 38, false)
    );
    assert_eq!(sim.state().climate().map_size, Some(MapSize::Duel));
    assert_eq!(
        sim.state()
            .players()
            .iter()
            .filter(|(_, p)| p.start_plot.is_some())
            .count(),
        4
    );
    let mut kinds = Vec::new();
    for p in (0..b.plot_count()).map(PlotId::from_index) {
        if let Some(k) = b.natural_wonder(p)
            && !kinds.contains(&k)
        {
            kinds.push(k);
        }
    }
    assert_eq!(kinds.len(), 2);
    let custom = MatchConfig::for_profile(MapProfile::Custom {
        width: 60,
        height: 38,
        wrap_x: false,
    });
    assert_eq!(custom.profile.stock_selection(), None);
    assert_eq!(
        (custom.roster.major_players, custom.roster.city_states),
        (8, 12)
    );
    assert_eq!(MatchConfig::default().roster.city_states, 2);
    let fallback = MatchConfig::for_profile(MapProfile::unlisted(true));
    assert_eq!(fallback.profile.dimensions(), (64, 32, true));
    let sim = Simulator::new_stock(fallback).unwrap();
    assert_eq!(sim.state().climate().map_size, None);
    assert_eq!(sim.state().board().plot_count(), 64 * 32);
}

#[test]
fn generation_options_preserve_default_matches_and_deterministically_change_deposits() {
    use c6_sim::{MapOptions, ResourceAbundance};
    let cfg = MatchConfig::default();
    let generate = |resources| {
        Simulator::new_stock(c6_sim::MatchConfig {
            options: MapOptions {
                resources,
                ..Default::default()
            },
            ..cfg
        })
        .unwrap()
    };
    let standard = generate(ResourceAbundance::Standard);
    assert_eq!(standard.state(), Simulator::new_stock(cfg).unwrap().state());
    for option in [
        ResourceAbundance::Sparse,
        ResourceAbundance::Abundant,
        ResourceAbundance::Random,
    ] {
        let sim = generate(option);
        let s = sim.state();
        let other = generate(option);
        assert_eq!(s, other.state());
        let b = s.board();
        assert!(
            (0..b.plot_count())
                .map(PlotId::from_index)
                .any(|p| b.resource(p) != standard.state().board().resource(p))
        );
        assert_eq!(s.rng().policy, standard.state().rng().policy);
    }
}

#[test]
fn balanced_and_legendary_starts_preserve_other_rng_streams_and_reload() {
    use c6_sim::{MapOptions, StartPosition};
    let cfg = MatchConfig::default();
    let standard = Simulator::new_stock(cfg).unwrap();
    for starts in [StartPosition::Balanced, StartPosition::Legendary] {
        let make = || {
            Simulator::new_stock(c6_sim::MatchConfig {
                options: MapOptions {
                    starts,
                    ..Default::default()
                },
                ..cfg
            })
            .unwrap()
        };
        let s = make();
        assert_eq!(s.state(), make().state());
        let rng = s.state().rng();
        assert_eq!(rng.gameplay, standard.state().rng().gameplay);
        assert_eq!(rng.policy, standard.state().rng().policy);
        assert_ne!(rng.map, standard.state().rng().map);
        let data = bincode::serialize(s.state()).unwrap();
        let copy: GameState = bincode::deserialize(&data).unwrap();
        assert_eq!(copy, *s.state());
        assert_eq!(
            copy.players()
                .iter()
                .filter(|(_, p)| p.start_plot.is_some())
                .count(),
            4
        );
    }
}

#[test]
fn rainfall_changes_vegetation_and_only_geographic_naming_advances_gameplay() {
    use c6_sim::{MapOptions, Rainfall};
    // Compare streams at map completion. Starting the first activation
    // also samples gameplay events whose eligibility depends on terrain.
    let make = |rainfall| {
        c6_sim::world::generate(c6_sim::MatchConfig {
            options: MapOptions {
                rainfall,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap()
    };
    let baseline = make(Rainfall::Standard);
    let cover = |sim: &c6_sim::state::GameState| {
        let b = sim.board();
        (0..b.plot_count())
            .map(PlotId::from_index)
            .filter(|&p| {
                matches!(
                    b.feature(p),
                    Feature::Woods | Feature::Rainforest | Feature::Marsh
                )
            })
            .count()
    };
    let dry = make(Rainfall::Arid);
    let wet = make(Rainfall::Wet);
    assert!(cover(&dry) < cover(&baseline) && cover(&baseline) < cover(&wet));
    let random = make(Rainfall::Random);
    assert_eq!(random, make(Rainfall::Random));
    // Initial sight names features on the gameplay stream. Rainfall
    // can change which features lie within the opening sight footprints.
    let named = |s: &GameState| {
        let d = &s.climate().disasters;
        d.rivers.iter().filter(|r| r.name.is_named()).count()
            + d.volcanoes.iter().filter(|v| v.name.is_named()).count()
            + s.board()
                .territories()
                .iter()
                .filter(|t| t.name.is_some())
                .count()
    };
    for sim in [dry, wet, random] {
        let rng = sim.rng();
        let mut actual = rng.gameplay;
        let mut expected = baseline.rng().gameplay;
        for _ in 0..named(&baseline) {
            actual.advance();
        }
        for _ in 0..named(&sim) {
            expected.advance();
        }
        assert_eq!(actual, expected);
        assert_eq!(rng.policy, baseline.rng().policy);
        assert_ne!(rng.map, baseline.rng().map);
    }
}

#[test]
fn layered_map_options_preserve_random_streams_across_replay_and_restore() {
    use c6_sim::{
        MapOptions, MapScript, MapSize, Rainfall, ResourceAbundance, SeaLevel, StartPosition,
        Temperature, WorldAge,
    };
    for script in [
        MapScript::Fractal,
        MapScript::SplinteredFractal,
        MapScript::SmallContinents,
        MapScript::IslandPlates,
    ] {
        let config = MatchConfig {
            game: c6_sim::GameSettings {
                map_seed: 17,
                ..MatchConfig::stock(MapSize::Duel, script).game
            },
            ..MatchConfig::stock(MapSize::Duel, script)
        };
        let options = MapOptions {
            temperature: Temperature::Random,
            world_age: WorldAge::Random,
            sea_level: SeaLevel::Random,
            resources: ResourceAbundance::Random,
            rainfall: Rainfall::Random,
            starts: StartPosition::Balanced,
        };
        let make = || Simulator::new_stock(c6_sim::MatchConfig { options, ..config }).unwrap();
        let sim = make();
        let bytes = bincode::serialize(sim.state()).unwrap();
        let resumed = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
        assert_eq!(resumed.state().rng().map, sim.state().rng().map);
        assert_eq!(
            bytes,
            bincode::serialize(make().state()).unwrap(),
            "{script:?}"
        );
        assert_eq!(
            bytes,
            bincode::serialize(resumed.state()).unwrap(),
            "{script:?}"
        );
    }
}
