use super::*;
use c6_core::EntityId;
use c6_rules::Feature;
use c6_sim::{MapProfile, MatchConfig};

#[test]
fn stock_landscapes_are_seeded_and_spread_settlers_across_fertile_land() {
    for (profile, count, wonders) in [
        (MapProfile::DuelPangaea, 2, 2),
        (MapProfile::StandardContinents, 6, 5),
    ] {
        let config = MatchConfig {
            profile,
            major_players: count,
            city_states: count,
            ..Default::default()
        };
        let sim = Simulator::new_stock(config);
        let state = sim.state();
        assert_eq!(state, Simulator::new_stock(config).state());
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
        for feature in [Feature::Lake, Feature::Floodplains, Feature::Volcano] {
            assert!(
                all.clone().any(|p| b.feature(p) == feature),
                "{profile:?} missing {feature:?}"
            );
        }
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
            .filter(|(_, u)| u.kind == stock_rules().1.settler)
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
            assert_ne!(b.continent(starts[0]), b.continent(starts[1]));
        }
    }
}

#[test]
fn board_reads_legacy_dense_columns_and_rejects_bad_terrain_codes() {
    let sim = Simulator::new_stock(MatchConfig::default());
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
            map_seed,
            ..Default::default()
        })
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
        let mut log = DeltaLog::new();
        let mut w = copy.world_mut(&mut log);
        assert_eq!(w.map_rng().below(192), expected);
        assert_eq!(copy.rng().gameplay, state.rng().gameplay);
        assert_eq!(copy.rng().policy, state.rng().policy);
    }
}
