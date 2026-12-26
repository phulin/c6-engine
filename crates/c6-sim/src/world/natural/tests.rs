use super::*;
use crate::{MapProfile, MatchConfig, SimRuntime, Simulator, movement, visibility};
use c6_core::BitMask64;
use c6_rules::{
    natural::{Landmark, SITES},
    stock_rules,
};
use c6_state::{Board, DeltaLog, GameState};

fn site(name: &str) -> &'static Landmark {
    &SITES.iter().find(|(n, _)| *n == name).unwrap().1
}
fn field(terrain: Terrain) -> GameState {
    GameState::new(1, 1, 100, Board::new(24, 14, true, terrain), 0)
}
fn footprint(s: &GameState, p: PlotId, name: &str, placed: &[PlotId]) -> Option<Vec<PlotId>> {
    let bases = [Terrain::Grassland; 336];
    let sites = Sites {
        board: s.board(),
        bases: &bases,
        placed,
        ice: &footprint::ice_exclusion(s.board()),
        cache: None,
    };
    let def = site(name);
    Some(sites.footprint(p, def)?[..def.shape.tiles()].to_vec())
}

#[test]
fn custom_pair_wraps_and_checks_both_cells_against_other_wonders_and_rivers() {
    let mut s = field(Terrain::Grassland);
    let at = |x: u32| PlotId::new(24 * 7 + x);
    let torres =
        |s: &GameState, placed: &[PlotId]| footprint(s, at(23), "Torres del Paine", placed);
    assert_eq!(torres(&s, &[]), Some(vec![at(23), at(0)]));
    assert!(torres(&s, &[at(8)]).is_none());
    assert!(torres(&s, &[at(9)]).is_some());
    s.world_mut(&mut DeltaLog::new())
        .set_river(at(1), Direction::East);
    assert!(torres(&s, &[]).is_none());
}

#[test]
fn native_and_custom_rotations_validate_each_tile() {
    let mut s = field(Terrain::Grassland);
    let p = PlotId::new(24 * 7 + 11);
    let g = s.board().geometry().clone();
    let n = |x, d| g.neighbor(x, d).unwrap();
    use Direction::*;
    let (ne, e, nw) = (n(p, NorthEast), n(p, East), n(p, NorthWest));
    let twice = n(ne, NorthEast);
    for (name, expected) in [
        ("Gobustan", vec![p, ne, e]),
        ("Chocolate Hills", vec![p, ne, e, n(e, NorthEast)]),
        ("Mount Roraima", vec![p, ne, twice, nw]),
        ("Zhangye Danxia", vec![p, ne, twice]),
    ] {
        let terrain = match name {
            "Gobustan" => Terrain::Plains,
            "Zhangye Danxia" => Terrain::Mountain,
            _ => Terrain::Grassland,
        };
        let s = field(terrain);
        assert_eq!(footprint(&s, p, name, &[]), Some(expected));
    }
    let sw = n(p, SouthWest);
    let se = n(p, SouthEast);
    assert!(footprint(&s, p, "Piopiotahi", &[]).is_none());
    for q in [n(se, SouthEast), n(sw, SouthEast), n(sw, SouthWest)] {
        s.world_mut(&mut DeltaLog::new())
            .set_terrain(q, Terrain::Coast, false);
    }
    assert_eq!(footprint(&s, p, "Piopiotahi", &[]), Some(vec![p, se, sw]));
    let mut s = field(Terrain::Grassland);
    for q in [sw, se] {
        s.world_mut(&mut DeltaLog::new())
            .set_terrain(q, Terrain::Coast, false);
    }
    for q in [p, e] {
        s.world_mut(&mut DeltaLog::new())
            .set_terrain(q, Terrain::Plains, true);
    }
    assert_eq!(footprint(&s, p, "Cliffs of Dover", &[]), Some(vec![p, e]));
}

#[test]
fn generated_footprints_match_sight_and_navigation_across_restart() {
    let (r, _) = stock_rules();
    for profile in [MapProfile::DuelPangaea, MapProfile::StandardContinents] {
        for map_seed in [1, 17] {
            let mut state = Simulator::new_stock(MatchConfig {
                map_seed,
                profile,
                ..Default::default()
            })
            .snapshot();
            let b = state.board();
            let wonders: Vec<_> = (0..b.plot_count())
                .map(PlotId::from_index)
                .filter_map(|p| Some((p, b.natural_wonder(p)?)))
                .collect();
            for &(p, k) in &wonders {
                let site = b.landmark(p).unwrap();
                assert!(b.resource(p).is_none());
                assert!(!b.is_hills(p));
                assert_ne!(b.terrain(p), Terrain::Mountain);
                assert_eq!(b.blocked_feature(p), site.impassable);
                assert_eq!(b.feature(p) == Feature::Volcano, site.eruption.is_some());
                assert_eq!(
                    wonders.iter().filter(|(_, other)| k == *other).count(),
                    site.shape.tiles()
                );
                assert!(
                    wonders
                        .iter()
                        .all(|&(q, x)| x == k || b.geometry().distance(p, q) > 8)
                );
            }
            let mut rt = SimRuntime::rebuild(&state);
            visibility::refresh_all(r, &mut state.world_mut(&mut DeltaLog::new()), &mut rt);
            let mut mask = BitMask64::EMPTY;
            for (id, _) in state.players().iter() {
                mask.insert(id.index());
            }
            visibility::verify_sight(r, &state, &rt, mask);
            let mut cold = SimRuntime::rebuild(&state);
            for (id, _) in state.units().iter() {
                assert_eq!(
                    movement::reachable_plots(r, &state, &mut rt, id),
                    movement::reachable_plots(r, &state, &mut cold, id)
                );
                rt.verify_navigation(r, &state).unwrap();
            }
        }
    }
}

#[test]
fn dlc_rotations_and_terrain_restrictions_include_secondary_tiles() {
    use Direction::*;
    let p = PlotId::new(24 * 7 + 23);
    let mut s = field(Terrain::Grassland);
    let [_, e, se, sw, _, _] = s.board().geometry().neighbors_raw(p);
    assert_eq!(footprint(&s, p, "Paititi", &[]), Some(vec![p, se, sw]));
    assert_eq!(footprint(&s, p, "Fountain of Youth", &[]), Some(vec![p]));
    let mut log = DeltaLog::new();
    for q in [sw, se] {
        s.world_mut(&mut log).set_terrain(q, Terrain::Coast, false);
    }
    assert_eq!(footprint(&s, p, "Giant's Causeway", &[]), Some(vec![p, sw]));
    assert!(footprint(&s, p, "Paititi", &[]).is_none());
    let mut s = field(Terrain::Tundra);
    assert_eq!(footprint(&s, p, "Eyjafjallajökull", &[]), Some(vec![p, e]));
    s.world_mut(&mut log)
        .set_terrain(e, Terrain::Grassland, false);
    assert!(footprint(&s, p, "Eyjafjallajökull", &[]).is_none());
    let mut s = field(Terrain::Desert);
    assert!(footprint(&s, p, "Uluru", &[]).is_some());
    s.world_mut(&mut log).set_terrain(e, Terrain::Plains, true);
    assert!(footprint(&s, p, "Uluru", &[]).is_none());
    let mut s = field(Terrain::Ocean);
    assert_eq!(footprint(&s, p, "Bermuda Triangle", &[]).unwrap().len(), 3);
    s.world_mut(&mut log).set_terrain(e, Terrain::Coast, false);
    assert!(footprint(&s, p, "Bermuda Triangle", &[]).is_none());
    let mut s = field(Terrain::Plains);
    for (q, d) in [(se, SouthEast), (sw, SouthEast), (sw, SouthWest)] {
        let water = s.board().geometry().neighbor(q, d).unwrap();
        s.world_mut(&mut log)
            .set_terrain(water, Terrain::Coast, false);
    }
    assert_eq!(footprint(&s, p, "Lysefjord", &[]), Some(vec![p, se, sw]));
}

#[test]
fn collection_order_preserves_board_ids_and_ha_long_bay_allows_river_mouths() {
    let mut order: Vec<_> = SITES.iter().enumerate().collect();
    order.sort_by_key(|(_, (_, s))| s.order);
    assert_eq!(
        order.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        [
            5, 6, 7, 8, 3, 9, 0, 10, 11, 12, 4, 13, 33, 26, 27, 28, 29, 14, 15, 16, 1, 17, 18, 19,
            20, 21, 22, 23, 24, 2, 25, 30, 31, 32
        ]
    );
    let mut s = field(Terrain::Grassland);
    let p = PlotId::new(24 * 7 + 8);
    let e = s.board().geometry().neighbor(p, Direction::East).unwrap();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for q in [p, e] {
        w.set_terrain(q, Terrain::Coast, false);
    }
    w.set_river(PlotId::new(p.index() as u32 - 1), Direction::West);
    assert!(footprint(&s, p, "Great Barrier Reef", &[]).is_none());
    assert_eq!(footprint(&s, p, "Hạ Long Bay", &[]), Some(vec![p, e]));
}

#[test]
fn ice_exclusion_matches_the_direct_distance_scan_across_wrap_and_radius_boundaries() {
    for (width, height) in [(1, 513), (15, 17), (16, 16), (44, 26), (84, 54), (106, 66)] {
        for wrap in [false, true] {
            let mut s = GameState::new(
                1,
                1,
                100,
                Board::new(width, height, wrap, Terrain::Coast),
                0,
            );
            let g = s.board().geometry().clone();
            let ice = [(0, 0), (0, height / 2), (width - 1, height - 1)]
                .map(|(x, y)| g.plot_at(x, y).unwrap());
            for p in ice {
                s.world_mut(&mut DeltaLog::new())
                    .set_feature(p, Feature::Ice);
            }
            let near = footprint::ice_exclusion(s.board());
            let radius = (s.board().plot_count() as u32 / 256).min(24);
            for (i, marked) in near.into_iter().enumerate() {
                let p = PlotId::from_index(i);
                assert_eq!(
                    marked,
                    ice.iter().any(|&q| g.distance(p, q) <= radius),
                    "{width}x{height} wrap={wrap} plot={i}"
                );
            }
        }
    }
}
