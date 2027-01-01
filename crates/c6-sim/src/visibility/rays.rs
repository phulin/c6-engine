//! Inward dependencies for each offset around a hex. Along a sector of
//! radius r, offset k has parents k and k-1 on ring r-1. The nearer parent
//! is selected by comparing 2*k with r. At the midpoint both rays matter.
use crate::state::Board;
use c6_core::PlotId;
use c6_rules::Terrain;

#[derive(Clone, Copy, Default)]
struct Ray {
    near: usize,
    far: usize,
    dir: usize,
    other: usize,
    tie: bool,
}

const fn ray(r: usize, index: usize) -> Ray {
    let sector = index / r;
    let k = index % r;
    let next = (sector + 1) % 6;
    let len = 6 * (r - 1);
    let first = (sector * (r - 1) + k) % len;
    let second = if k == 0 {
        first
    } else {
        sector * (r - 1) + k - 1
    };
    if 2 * k <= r {
        Ray {
            near: first,
            far: second,
            dir: sector,
            other: if k == 0 { sector } else { next },
            tie: 2 * k == r,
        }
    } else {
        Ray {
            near: second,
            far: first,
            dir: next,
            other: sector,
            tie: false,
        }
    }
}

const RAYS: [Ray; 84] = {
    let mut table = [ray(2, 0); 84];
    let mut r = 2;
    let mut n = 0;
    while r <= 5 {
        let mut i = 0;
        while i < 6 * r {
            table[n] = ray(r, i);
            n += 1;
            i += 1;
        }
        r += 1;
    }
    table
};

#[derive(Clone, Copy)]
struct Sample {
    plot: PlotId,
    level: u8,
    half: bool,
}
const EMPTY: Sample = Sample {
    plot: PlotId::NONE,
    level: 0,
    half: false,
};
pub(super) fn level(board: &Board, p: PlotId) -> u8 {
    height(
        board.terrain(p),
        board.is_hills(p),
        board.feature(p),
        board.landmark(p),
        false,
    )
}
// XP2 uses the same stock terrain values for SightModifier (the
// observer) and SightThroughModifier (the target and intervening plots).
pub(super) fn elevation(terrain: Terrain, hills: bool) -> u8 {
    if terrain == Terrain::Mountain {
        2
    } else {
        hills as u8
    }
}

pub(super) fn height(
    terrain: Terrain,
    hills: bool,
    feature: c6_rules::Feature,
    site: Option<&c6_rules::natural::Landmark>,
    through: bool,
) -> u8 {
    elevation(terrain, hills)
        + if through {
            0
        } else {
            site.map_or(feature.blocks_sight() as u8, |s| s.sight)
        }
}

// XP2 compares the two perpendicular distances in map coordinates,
// after wrapping the target and each parent. Across the seam their
// relative order can differ from the unwrapped sector table. Doubling X
// makes every determinant integral, so the 0.05 tolerance means equality.
fn inward_order(
    g: &c6_core::HexGeometry,
    origin: PlotId,
    target: PlotId,
    a: PlotId,
    b: PlotId,
) -> std::cmp::Ordering {
    let coord = |p| {
        let c = g.coord(p);
        (2 * i64::from(c.x) + i64::from(c.y & 1), i64::from(c.y))
    };
    let (x, y) = coord(origin);
    let (tx, ty) = coord(target);
    let distance = |p| {
        let (px, py) = coord(p);
        ((px - x) * (ty - y) - (py - y) * (tx - x)).abs()
    };
    distance(a).cmp(&distance(b))
}

pub(super) fn near_seam(g: &c6_core::HexGeometry, p: PlotId, radius: u32) -> bool {
    if !g.wrap_x() {
        return false;
    }
    let x = g.coord(p).x;
    u32::from(x.min(g.width() - 1 - x)) < radius
}

// Visit rings in order with two scratch rows. Stock ranges stay on the stack.
pub(super) fn visit(
    board: &Board,
    origin: PlotId,
    radius: u32,
    eye: u8,
    height_at: impl Fn(PlotId) -> u8,
    visit: &mut impl FnMut(usize),
) {
    scan::<false>(board, origin, radius, eye, height_at, visit);
}

// Unit sight visits each ring clockwise. The first step goes northeast
// from the preceding ring's northwest corner.
pub(super) fn scan<const ORDERED: bool>(
    board: &Board,
    origin: PlotId,
    radius: u32,
    eye: u8,
    height_at: impl Fn(PlotId) -> u8,
    visit: &mut impl FnMut(usize),
) {
    walk::<ORDERED>(board, origin, radius, eye, height_at, |_, p, visible| {
        if visible {
            visit(p.index());
        }
    });
}

// The slot is independent of clipped edges and blockers, so a bit always
// denotes the same relative hex and bit order is the native reveal order.
pub(super) fn walk<const ORDERED: bool>(
    board: &Board,
    origin: PlotId,
    radius: u32,
    eye: u8,
    height_at: impl Fn(PlotId) -> u8,
    mut visit: impl FnMut(usize, PlotId, bool),
) {
    let g = board.geometry();
    let range = radius.min(g.width() as u32 + g.height() as u32) as usize;
    let seam = near_seam(g, origin, radius);
    let mut small = [EMPTY; 60];
    let mut large;
    let rows = if range <= 5 {
        &mut small[..]
    } else {
        large = vec![EMPTY; 12 * range];
        &mut large[..]
    };
    let (mut prev, mut curr) = rows.split_at_mut(6 * range);
    for (s, n) in prev.iter_mut().zip(g.neighbors_raw(origin)) {
        if n.is_some() {
            *s = Sample {
                plot: n,
                level: height_at(n),
                half: false,
            };
        }
    }

    let mut idx = 0;
    for r in 2..=range {
        for step in 0..6 * r {
            let i = if ORDERED {
                (step + 5 * r + 1) % (6 * r)
            } else {
                step
            };
            let out = &mut curr[i];
            let edge = if r <= 5 { RAYS[idx + i] } else { ray(r, i) };
            let a = prev[edge.near];
            let b = prev[edge.far];
            *out = EMPTY;
            let p = if a.plot.is_some() {
                g.neighbors_raw(a.plot)[edge.dir]
            } else if b.plot.is_some() {
                g.neighbors_raw(b.plot)[edge.other]
            } else {
                continue;
            };
            if p.is_none()
                || g.wrap_x() && 2 * r >= g.width() as usize && g.distance(origin, p) != r as u32
            {
                continue;
            }
            let height = height_at(p);
            let (sample, visible) = compare(g, origin, p, a, b, seam, edge.tie, height, eye);
            *out = sample;
            visit(7 + idx + step, p, visible);
        }
        idx += 6 * r;
        std::mem::swap(&mut prev, &mut curr);
    }
}

#[inline]
fn compare(
    g: &c6_core::HexGeometry,
    origin: PlotId,
    p: PlotId,
    a: Sample,
    b: Sample,
    seam: bool,
    tie: bool,
    height: u8,
    eye: u8,
) -> (Sample, bool) {
    let mut half = false;
    let obstruction = if b.plot.is_none() {
        a.level
    } else if a.plot.is_none() || a.half && !b.half {
        b.level
    } else if !a.half && !b.half && a.level != b.level {
        let order = if seam {
            inward_order(g, origin, p, a.plot, b.plot)
        } else if tie {
            std::cmp::Ordering::Equal
        } else {
            std::cmp::Ordering::Less
        };
        match order {
            std::cmp::Ordering::Less => a.level,
            std::cmp::Ordering::Greater => b.level,
            std::cmp::Ordering::Equal => {
                half = a.level.max(b.level) > height;
                a.level.min(b.level)
            }
        }
    } else {
        a.level
    };
    let out = Sample {
        plot: p,
        level: obstruction.max(height),
        half,
    };

    (out, obstruction <= eye || height > obstruction)
}

// A changed hex can only affect the rays passing through it. Include
// both parents of every affected target, even when only one changed.
#[derive(Clone, Copy)]
struct Slot {
    near: usize,
    far: usize,
    tie: bool,
    opposite: usize,
    recast: u64,
}

const SLOTS: [Slot; 61] = {
    let mut slots = [Slot {
        near: 0,
        far: 0,
        tie: false,
        opposite: 0,
        recast: 0,
    }; 61];
    let mut start = 1;
    let mut r = 1;
    while r <= 4 {
        let mut step = 0;
        while step < 6 * r {
            let slot = &mut slots[start + step];
            slot.opposite = start + (step + 3 * r) % (6 * r);
            if r >= 2 {
                let edge = ray(r, (step + 5 * r + 1) % (6 * r));
                let len = 6 * (r - 1);
                slot.near = start - len + (edge.near + r - 2) % len;
                slot.far = start - len + (edge.far + r - 2) % len;
                slot.tie = edge.tie;
            }
            step += 1;
        }
        start += 6 * r;
        r += 1;
    }
    let mut i = 1;
    while i < 61 {
        let mut seen = 1u64 << i;
        let mut j = 7;
        while j < 61 {
            if seen & ((1 << slots[j].near) | (1 << slots[j].far)) != 0 {
                seen |= 1 << j;
            }
            j += 1;
        }
        while j > 7 {
            j -= 1;
            if seen & (1 << j) != 0 {
                seen |= (1 << slots[j].near) | (1 << slots[j].far);
            }
        }
        slots[i].recast = seen;
        i += 1;
    }
    slots
};

pub(super) fn opposite(i: usize) -> usize {
    SLOTS[i].opposite
}

pub(super) fn recast(
    b: &Board,
    plots: &[PlotId; 61],
    eye: u8,
    changed: usize,
    through: bool,
    mask: &mut u64,
) {
    let origin = plots[0];
    let g = b.geometry();
    let seam = near_seam(g, origin, 4);
    let mut samples = [EMPTY; 61];
    for i in c6_core::BitMask64(SLOTS[changed].recast).iter_ones() {
        let p = plots[i];
        if p.is_none() {
            continue;
        }
        let h = if through {
            elevation(b.terrain(p), b.is_hills(p))
        } else {
            level(b, p)
        };
        if i <= 6 {
            samples[i] = Sample {
                plot: p,
                level: h,
                half: false,
            };
            continue;
        }
        let slot = &SLOTS[i];
        let (sample, visible) = compare(
            g,
            origin,
            p,
            samples[slot.near],
            samples[slot.far],
            seam,
            slot.tie,
            h,
            eye,
        );
        samples[i] = sample;
        *mask = (*mask & !(1 << i)) | ((visible as u64) << i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GameState;
    use c6_core::{BitSet, EntityId};
    #[test]
    fn open_rings_match_disks_on_edges_and_seams() {
        for (w, wrap) in [(13, false), (13, true), (6, true)] {
            let b = Board::new(w, 11, wrap, Terrain::Grassland);
            for i in 0..b.plot_count() {
                let p = PlotId::from_index(i);
                for r in 3..=6 {
                    let mut actual = BitSet::new(b.plot_count());
                    super::super::visit_sight(&b, p, r, |j, _| {
                        actual.insert(j);
                    });
                    let mut expected = BitSet::new(b.plot_count());
                    for (n, _) in b.geometry().in_radius(p, r) {
                        expected.insert(n.index());
                    }
                    assert_eq!(actual, expected, "origin {p:?}, range {r}, width {w}");
                }
            }
        }
    }

    #[test]
    fn sight_does_not_bend_around_a_mountain() {
        let mut s = GameState::new(
            Board::new(13, 11, false, Terrain::Grassland),
            crate::GameSettings {
                seed: 0,
                map_seed: 0,
                turn_limit: 10,
                ..Default::default()
            },
        );
        let p = |x: u32| PlotId::new(5 * 13 + x);
        s.world_mut(&mut crate::SimRuntime::setup())
            .set_terrain(p(6), Terrain::Mountain, false);
        let mut seen = BitSet::new(143);
        super::super::visit_sight(s.board(), p(5), 5, |i, _| {
            seen.insert(i);
        });
        assert!(seen.contains(p(6).index()));
        assert!(!seen.contains(p(10).index()));
        assert!(seen.contains(p(0).index()));
    }
}
