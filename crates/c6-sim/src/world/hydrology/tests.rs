use super::*;
use crate::state::GameState;

fn field(seed: u64) -> GameState {
    let mut s = GameState::new(
        Board::new(40, 24, true, Terrain::Grassland),
        crate::GameSettings {
            map_seed: seed,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for i in 0..960 {
        let p = PlotId::from_index(i);
        if !(80..880).contains(&i) {
            w.set_terrain(p, Terrain::Coast, false);
        } else if i % 6 == 0 {
            w.set_terrain(p, Terrain::Grassland, true);
        } else if i % 13 == 0 {
            w.set_terrain(p, Terrain::Desert, false);
        }
    }
    s
}

fn hash(data: impl Iterator<Item = u32>) -> u32 {
    data.fold(0, |a, b| a.wrapping_mul(31).wrapping_add(b))
}

#[test]
fn xp2_river_edge_order_and_lake_expansion_match_stock_scripts() {
    // Run XP2 RiversLakes with native draws and the map host's N..NW
    // order for the six keyed flow candidates (LuaJIT pairs differs).
    // Hash ordered (plot, side, ID) triples and lake indices separately.
    for (seed, rivers, before, expected) in [
        (
            17,
            (242, 2550045036),
            (174856019, 1222),
            [
                (583086316, 1499, 7, 725295264),
                (4240772795, 1502, 14, 2871175700),
                (4240772795, 1502, 14, 2871175700),
            ],
        ),
        (
            9,
            (252, 3254761610),
            (1036241166, 1281),
            [
                (1521852176, 1535, 17, 3023013176),
                (74659540, 1547, 29, 650369102),
                (2989782758, 1545, 33, 1273994969),
            ],
        ),
        (
            37,
            (227, 707414641),
            (394572118, 1205),
            [
                (3724648258, 1497, 11, 2189961996),
                (2455255433, 1500, 16, 3529537703),
                (1916314059, 1506, 19, 1457984476),
            ],
        ),
    ] {
        let mut s = field(seed);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let mut rng = w.state().rng().map;
        let mut drainage = Drainage::new(&mut w);
        drainage.rivers(&mut w, &mut rng);
        let digest = hash(drainage.banks.chunks_exact(2).flat_map(|pair| {
            let (p, id, side) = pair[0];
            let (q, other, opposite) = pair[1];
            let d = Direction::ALL[side.trailing_zeros() as usize];
            assert_eq!(w.state().board().geometry().neighbor(p, d), Some(q));
            assert_eq!((other, opposite), (id, d.opposite().bit()));
            [p.raw(), side.trailing_zeros(), id]
        }));
        assert_eq!((drainage.banks.len() / 2, digest), rivers);
        assert_eq!((rng.seed(), rng.call_count()), before);
        for (script, water) in [
            MapScript::IslandPlates,
            MapScript::Continents,
            MapScript::Pangaea,
        ]
        .into_iter()
        .zip(expected)
        {
            let mut s = field(seed);
            let old = s.rng().gameplay;
            let edges = generate(&mut s.world_mut(&mut context), MapSize::Tiny, script);
            assert_eq!(edges, drainage.banks);
            assert_eq!(old, s.rng().gameplay);
            let map = s.rng().map;
            let (seed, calls, n, checksum) = water;
            assert_eq!((map.seed(), map.call_count()), (seed, calls));
            let b = s.board();
            let lakes = (80..880)
                .map(PlotId::new)
                .filter(|&p| b.terrain(p).is_water());
            assert_eq!(
                (
                    lakes.clone().count(),
                    hash(lakes.map(|p| {
                        assert_eq!(b.feature(p), Feature::Lake);
                        assert!(!b.has_any_river(p));
                        assert!(neighbors(b, p).all(|q| !b.has_any_river(q)));
                        p.raw()
                    }))
                ),
                (n, checksum)
            );
        }
    }
}

#[test]
fn connected_water_crosses_seam_and_only_small_basins_supply_fresh_water() {
    let mut s = GameState::new(
        Board::new(20, 12, true, Terrain::Plains),
        crate::GameSettings {
            map_seed: 9,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (row, width) in [(2, 9), (8, 10)] {
        for x in 0..width {
            w.set_terrain(PlotId::new(row * 20 + (x + 16) % 20), Terrain::Coast, false);
        }
    }
    Drainage::new(&mut w);
    let b = w.state().board();
    for x in [0, 19] {
        assert_eq!(b.feature(PlotId::new(40 + x)), Feature::Lake);
        assert!(b.has_fresh_water(PlotId::new(60 + x)));
        assert_eq!(b.feature(PlotId::new(160 + x)), Feature::None);
        assert!(!b.has_fresh_water(PlotId::new(180 + x)));
    }
}

#[test]
fn cliffs_use_original_hills_and_require_flat_coast_in_the_same_passable_area() {
    for case in 0..6 {
        let mut s = GameState::new(
            Board::new(20, 12, true, Terrain::Coast),
            crate::GameSettings {
                map_seed: 2,
                ..Default::default()
            },
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let p = PlotId::new(100);
        let east = PlotId::new(101);
        let west = PlotId::new(119);
        let mut original = BitSet::new(240);
        if case != 1 {
            original.insert(p.index());
        }
        w.set_terrain(p, Terrain::Grassland, true);
        w.set_terrain(east, Terrain::Grassland, case == 2);
        match case {
            3 => w.set_feature(west, Feature::Ice),
            4 => {
                w.set_terrain(PlotId::new(102), Terrain::Grassland, false);
                w.set_river(east, East);
            }
            5 => {
                w.set_terrain(PlotId::new(0), Terrain::Grassland, false);
                w.set_terrain(PlotId::new(1), Terrain::Grassland, false);
                w.set_river(PlotId::new(0), East);
            }
            _ => {}
        }
        let rng = w.state().rng().map;
        cliffs(&mut w, &original);
        let b = w.state().board();
        assert_eq!(b.crosses_cliff(p, west), case == 0);
        assert_eq!(b.crosses_cliff(west, p), b.crosses_cliff(p, west));
        assert!(!b.crosses_cliff(p, east));
        assert_eq!(w.state().rng().map, rng);
    }
}
