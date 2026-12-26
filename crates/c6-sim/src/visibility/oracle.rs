//! Slow coordinate-based oracle for the inward-ring sight rules. Independent
//! of the sector table, its indexing, and the two-row propagation algorithm.
use super::visit_sight;
use c6_core::{BitSet, EntityId, PlotId};
use c6_rules::{Feature, Terrain};
use c6_state::{Board, DeltaLog, GameState};

fn reference(board: &Board, origin: PlotId, radius: u32) -> BitSet {
    let g = board.geometry();
    let mut seen = BitSet::new(g.plot_count());
    let mut obstruction = vec![(0, false); g.plot_count()];
    let eye = board.is_hills(origin) as u8;
    let offset = |p| {
        let a = g.coord(origin);
        let b = g.coord(p);
        let y = b.y as i32 - a.y as i32;
        let mut x = 2 * (b.x as i32 - a.x as i32) + (b.y & 1) as i32 - (a.y & 1) as i32;
        let width = g.width() as i32;
        if g.wrap_x() {
            x = (x + width).rem_euclid(2 * width) - width;
        }
        (x, y)
    };
    seen.insert(origin.index());
    for ring in 1..=radius {
        for i in 0..g.plot_count() {
            let p = PlotId::from_index(i);
            if g.distance(origin, p) != ring {
                continue;
            }
            let h = if board.terrain(p) == Terrain::Mountain {
                3
            } else {
                board.is_hills(p) as u8 + board.feature(p).blocks_sight() as u8
            };
            let (x, y) = offset(p);
            let mut parents = Vec::new();
            for n in g.neighbors_raw(p) {
                if n.is_none() || g.distance(origin, n) != ring - 1 {
                    continue;
                }
                let (nx, ny) = offset(n);
                let (height, partial) = obstruction[n.index()];
                parents.push((partial, (x * ny - y * nx).abs(), height));
            }
            parents.sort_unstable();
            let (partial, distance, low) = parents[0];
            let split = !partial
                && parents.get(1).is_some_and(|&(other, dist, high)| {
                    !other && distance == dist && high != low && high > h
                });
            obstruction[i] = (h.max(low), split);
            if eye >= low || h > low {
                seen.insert(i);
            }
        }
    }
    seen
}

#[test]
fn rays_match_coordinate_oracle_over_mixed_terrain_and_wrapped_seams() {
    let mut random = 314159u32;
    for wrap in [false, true] {
        for _ in 0..4 {
            let mut state =
                GameState::new(0, 0, 10, Board::new(13, 11, wrap, Terrain::Grassland), 0);
            let mut changes = DeltaLog::new();
            let mut world = state.world_mut(&mut changes);
            for i in 0..143 {
                random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                let p = PlotId::from_index(i);
                if random % 9 == 0 {
                    world.set_terrain(p, Terrain::Mountain, false);
                } else {
                    world.set_terrain(p, Terrain::Grassland, random & 16 != 0);
                    match random % 4 {
                        1 => world.set_feature(p, Feature::Woods),
                        2 => world.set_feature(p, Feature::Rainforest),
                        _ => {}
                    }
                }
            }
            let b = state.board();
            for i in 0..143 {
                let origin = PlotId::from_index(i);
                for radius in 3..=5 {
                    let mut actual = BitSet::new(143);
                    visit_sight(b, origin, radius, b.is_hills(origin), |j, _| {
                        actual.insert(j);
                    });
                    let expected = reference(b, origin, radius);
                    assert_eq!(actual, expected, "origin={i} radius={radius} wrap={wrap}");
                }
            }
        }
    }
}
