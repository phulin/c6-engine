//! Pointy-top odd-r hex geometry (matching Civilization VI's grid) with
//! precomputed flat neighbor tables for branch-free O(1) adjacency lookups.

use crate::ids::{EntityId, PlotId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The 6 hex directions in clockwise order from North-East.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    NorthEast = 0,
    East = 1,
    SouthEast = 2,
    SouthWest = 3,
    West = 4,
    NorthWest = 5,
}

impl Direction {
    pub const ALL: [Self; 6] = [
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::SouthWest,
        Self::West,
        Self::NorthWest,
    ];

    #[inline]
    pub const fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    #[inline]
    pub const fn opposite(self) -> Self {
        Self::ALL[((self as usize) + 3) % 6]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HexCoord {
    pub x: u16,
    pub y: u16,
}

/// Precomputed hex map geometry.
/// `neighbors[plot][dir]` holds `PlotId::NONE` when crossing a non-wrapping map edge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Dimensions")]
pub struct HexGeometry {
    width: u16,
    height: u16,
    wrap_x: bool,
    // A checkpoint shares only immutable topology. Deserialization rebuilds
    // the table from the dimensions as before.
    #[serde(skip_serializing)]
    neighbors: Arc<[[PlotId; 6]]>,
}

#[derive(Deserialize)]
struct Dimensions {
    width: u16,
    height: u16,
    wrap_x: bool,
}

impl TryFrom<Dimensions> for HexGeometry {
    type Error = &'static str;
    fn try_from(d: Dimensions) -> Result<Self, Self::Error> {
        let count = d.width as usize * d.height as usize;
        if count == 0 || count > 16_777_216 {
            return Err("invalid board dimensions");
        }
        Ok(Self::new(d.width, d.height, d.wrap_x))
    }
}

impl HexGeometry {
    pub fn new(width: u16, height: u16, wrap_x: bool) -> Self {
        assert!(width > 0 && height > 0, "map dimensions must be non-zero");
        let count = width as usize * height as usize;
        let mut neighbors = vec![[PlotId::NONE; 6]; count];
        for y in 0..height {
            let odd = (y & 1) == 1;
            // Pointy-top odd-r neighbor offsets matching Civ VI (y=0 at south/bottom or top consistently):
            // Even rows shift left on NE/SE; odd rows shift right on NE/SE.
            let deltas: [(i32, i32); 6] = if odd {
                [(1, 1), (1, 0), (1, -1), (0, -1), (-1, 0), (0, 1)]
            } else {
                [(0, 1), (1, 0), (0, -1), (-1, -1), (-1, 0), (-1, 1)]
            };
            for x in 0..width {
                let idx = y as usize * width as usize + x as usize;
                for (dir_idx, &(dx, dy)) in deltas.iter().enumerate() {
                    let ny = y as i32 + dy;
                    if ny < 0 || ny >= height as i32 {
                        continue;
                    }
                    let mut nx = x as i32 + dx;
                    if wrap_x {
                        nx = nx.rem_euclid(width as i32);
                    } else if nx < 0 || nx >= width as i32 {
                        continue;
                    }
                    neighbors[idx][dir_idx] =
                        PlotId::from_index(ny as usize * width as usize + nx as usize);
                }
            }
        }
        Self {
            width,
            height,
            wrap_x,
            neighbors: neighbors.into(),
        }
    }

    #[inline]
    pub const fn width(&self) -> u16 {
        self.width
    }

    #[inline]
    pub const fn height(&self) -> u16 {
        self.height
    }

    #[inline]
    pub const fn wrap_x(&self) -> bool {
        self.wrap_x
    }

    #[inline]
    pub const fn plot_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    #[inline]
    pub fn plot_at(&self, x: u16, y: u16) -> Option<PlotId> {
        if x < self.width && y < self.height {
            Some(PlotId::from_index(
                y as usize * self.width as usize + x as usize,
            ))
        } else {
            None
        }
    }

    #[inline]
    pub fn coord(&self, plot: PlotId) -> HexCoord {
        let idx = plot.index();
        HexCoord {
            x: (idx % self.width as usize) as u16,
            y: (idx / self.width as usize) as u16,
        }
    }

    #[inline]
    pub fn neighbors_raw(&self, plot: PlotId) -> [PlotId; 6] {
        self.neighbors[plot.index()]
    }

    #[inline]
    pub fn neighbor(&self, plot: PlotId, dir: Direction) -> Option<PlotId> {
        self.neighbors[plot.index()][dir as usize].into_option()
    }

    /// XP2 GetDirectionToPlot uses the signs of the wrapped axial deltas,
    /// including for nonadjacent plots connected by a mountain tunnel.
    pub fn direction_to(&self, origin: PlotId, to: PlotId) -> Option<Direction> {
        if origin == to || origin.is_none() || to.is_none() {
            return None;
        }
        use Direction::*;
        let a = self.coord(origin);
        let b = self.coord(to);
        let mut dx = i32::from(b.x) - i32::from(b.y / 2) - i32::from(a.x) + i32::from(a.y / 2);
        let width = i32::from(self.width());
        if self.wrap_x() && dx.abs() * 2 > width {
            dx -= dx.signum() * width;
        }
        Some(if b.y > a.y {
            if dx < 0 { NorthWest } else { NorthEast }
        } else if b.y < a.y {
            if dx > 0 { SouthEast } else { SouthWest }
        } else if dx > 0 {
            East
        } else {
            West
        })
    }

    #[inline]
    pub fn direction_between(&self, from: PlotId, to: PlotId) -> Option<Direction> {
        // A clipped edge contains the sentinel, never a real neighbor.
        if to.is_none() {
            return None;
        }
        let raw = *self.neighbors.get(from.index())?;
        for dir in Direction::ALL {
            if raw[dir as usize] == to {
                return Some(dir);
            }
        }
        None
    }

    #[inline]
    pub fn is_adjacent(&self, a: PlotId, b: PlotId) -> bool {
        self.direction_between(a, b).is_some()
    }

    /// Exact hex grid distance taking cylindrical `wrap_x` into account.
    #[inline]
    pub fn distance(&self, a: PlotId, b: PlotId) -> u32 {
        if a == b {
            return 0;
        }
        let ca = self.coord(a);
        let cb = self.coord(b);
        let direct = Self::odd_r_distance(ca.x as i32, ca.y as i32, cb.x as i32, cb.y as i32);
        if !self.wrap_x {
            return direct;
        }
        let w = self.width as i32;
        let wrap_left =
            Self::odd_r_distance(ca.x as i32, ca.y as i32, cb.x as i32 - w, cb.y as i32);
        let wrap_right =
            Self::odd_r_distance(ca.x as i32, ca.y as i32, cb.x as i32 + w, cb.y as i32);
        direct.min(wrap_left).min(wrap_right)
    }

    #[inline]
    fn odd_r_distance(ax: i32, ay: i32, bx: i32, by: i32) -> u32 {
        // Odd-r offset to cube coordinates: q = x - (y - (y&1))/2, r = y
        let aq = ax - ((ay - (ay & 1)) >> 1);
        let ar = ay;
        let as_ = -aq - ar;
        let bq = bx - ((by - (by & 1)) >> 1);
        let br = by;
        let bs = -bq - br;
        ((aq - bq).abs().max((ar - br).abs()).max((as_ - bs).abs())) as u32
    }

    /// Center followed by successive rings in the stock IterateNeighbors
    /// order. Use this when the first qualifying plot wins. Offsets are
    /// resolved from the center so a clipped corner never hides a valid edge.
    pub fn neighborhood(&self, center: PlotId, radius: u16) -> impl Iterator<Item = PlotId> + '_ {
        // Each corner is paired with the tangent along its outgoing edge.
        const EDGES: [((i32, i32), (i32, i32)); 6] = [
            ((0, 1), (-1, 0)),
            ((-1, 0), (1, -1)),
            ((1, -1), (0, 1)),
            ((0, -1), (1, 0)),
            ((1, 0), (-1, 1)),
            ((-1, 1), (0, -1)),
        ];
        self.rings(center, radius, EDGES)
    }

    /// City plots are indexed from northeast clockwise, independently
    /// of neighbor enumeration. This order breaks ties between workers.
    pub fn city_plots(&self, center: PlotId) -> impl Iterator<Item = PlotId> + '_ {
        let mut narrow = (self.wrap_x && self.width < 7).then(Vec::new);
        self.rings(
            center,
            3,
            [
                ((0, 1), (1, -1)),
                ((1, 0), (0, -1)),
                ((1, -1), (-1, 0)),
                ((0, -1), (-1, 1)),
                ((-1, 0), (0, 1)),
                ((-1, 1), (1, 0)),
            ],
        )
        .filter(move |&p| {
            let Some(seen) = &mut narrow else {
                return true;
            };
            if seen.contains(&p) {
                return false;
            }
            seen.push(p);
            true
        })
    }

    fn rings(
        &self,
        center: PlotId,
        radius: u16,
        edges: [((i32, i32), (i32, i32)); 6],
    ) -> impl Iterator<Item = PlotId> + '_ {
        let c = self.coord(center);
        let row = i32::from(c.y);
        let q = i32::from(c.x) - row / 2;
        std::iter::once(center).chain((1..=i32::from(radius)).flat_map(move |r| {
            edges.into_iter().flat_map(move |((a, b), (da, db))| {
                (0..r).filter_map(move |step| {
                    let y = row + b * r + db * step;
                    if !(0..i32::from(self.height)).contains(&y) {
                        return None;
                    }
                    let mut x = q + a * r + da * step + y / 2;
                    if self.wrap_x {
                        x = x.rem_euclid(i32::from(self.width));
                    }
                    if !(0..i32::from(self.width)).contains(&x) {
                        return None;
                    }
                    self.plot_at(x as u16, y as u16)
                })
            })
        }))
    }

    /// Center first, followed by row-major plots in the clipped/wrapped bounding box.
    pub fn in_radius(
        &self,
        center: PlotId,
        radius: u32,
    ) -> impl Iterator<Item = (PlotId, u32)> + '_ {
        let c = self.coord(center);
        let r = radius.min(self.width as u32 + self.height as u32) as i32;
        let w = self.width as i32;
        let x = c.x as i32;
        let y = c.y as i32;
        let whole_row = self.wrap_x && 2 * r + 1 >= w;
        let rows = (y - r).max(0)..=(y + r).min(self.height as i32 - 1);
        std::iter::once((center, 0)).chain(rows.flat_map(move |row| {
            // In axial coordinates the intersection of |dq| <= r and
            // |dq + dr| <= r gives a contiguous span on this row.
            let dr = row - y;
            let origin = x + row / 2 - y / 2;
            let lo = origin - r + (-dr).max(0);
            let hi = origin + r - dr.max(0);
            let span = if whole_row {
                0..=w - 1
            } else if self.wrap_x {
                lo..=hi
            } else {
                lo.max(0)..=hi.min(w - 1)
            };
            span.filter_map(move |col| {
                let x = if col < 0 {
                    col + w
                } else if col >= w {
                    col - w
                } else {
                    col
                };
                let plot = PlotId::from_index(row as usize * w as usize + x as usize);
                if plot == center {
                    return None;
                }
                if whole_row {
                    let dist = self.distance(center, plot);
                    return (dist <= radius).then_some((plot, dist));
                }
                let dq = col - origin;
                Some((plot, dr.abs().max(dq.abs()).max((dr + dq).abs()) as u32))
            })
        }))
    }

    pub fn for_each_in_radius(&self, center: PlotId, radius: u32, mut f: impl FnMut(PlotId, u32)) {
        for (plot, dist) in self.in_radius(center, radius) {
            f(plot, dist);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_plots_start_northeast_and_follow_clockwise_rings_across_the_seam() {
        let map = HexGeometry::new(10, 8, true);
        let center = map.plot_at(0, 3).unwrap();
        let plots = map.city_plots(center).collect::<Vec<_>>();
        assert_eq!(plots.len(), 37);
        assert_eq!(&plots[1..7], map.neighbors_raw(center).as_slice());
        for (i, p) in plots.iter().enumerate() {
            assert!(!plots[..i].contains(p));
            assert_eq!(
                map.distance(center, *p),
                match i {
                    0 => 0,
                    1..=6 => 1,
                    7..=18 => 2,
                    _ => 3,
                }
            );
        }
        assert_eq!(plots[7], map.plot_at(1, 5).unwrap());
        assert_eq!(plots[8], map.plot_at(2, 4).unwrap());
    }

    #[test]
    fn neighborhood_order_is_stable_on_the_seam_and_clipped_rings() {
        let g = HexGeometry::new(9, 7, true);
        let p = g.plot_at(0, 2).unwrap();
        let coordinates = g
            .neighborhood(p, 2)
            .map(|p| {
                let c = g.coord(p);
                (c.x, c.y)
            })
            .collect::<Vec<_>>();
        assert_eq!(
            coordinates,
            [
                (0, 2),
                (0, 3),
                (8, 2),
                (0, 1),
                (8, 1),
                (1, 2),
                (8, 3),
                (1, 4),
                (0, 4),
                (7, 2),
                (7, 1),
                (1, 0),
                (1, 1),
                (8, 0),
                (0, 0),
                (2, 2),
                (1, 3),
                (8, 4),
                (7, 3)
            ]
        );
        for wrap in [false, true] {
            let g = HexGeometry::new(9, 7, wrap);
            for i in 0..g.plot_count() {
                let p = PlotId::from_index(i);
                let mut actual = g.neighborhood(p, 3).collect::<Vec<_>>();
                let mut expected = g.in_radius(p, 3).map(|(q, _)| q).collect::<Vec<_>>();
                actual.sort_unstable();
                expected.sort_unstable();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn radius_matches_distance_without_duplicates() {
        for wrap in [false, true] {
            for width in [3, 8, 15] {
                let g = HexGeometry::new(width, 8, wrap);
                for i in 0..g.plot_count() {
                    let center = PlotId::from_index(i);
                    for radius in [0, 1, 2, 3, 6, 50] {
                        let mut actual: Vec<_> = g.in_radius(center, radius).collect();
                        assert_eq!(actual.first(), Some(&(center, 0)));
                        actual.sort_unstable();
                        let expected: Vec<_> = (0..g.plot_count())
                            .map(PlotId::from_index)
                            .map(|p| (p, g.distance(center, p)))
                            .filter(|&(_, d)| d <= radius)
                            .collect();
                        assert_eq!(actual, expected);
                    }
                }
            }
        }
    }

    #[test]
    fn cloned_maps_share_the_immutable_neighbor_table() {
        let g = HexGeometry::new(84, 54, true);
        let snapshot = g.clone();
        assert!(Arc::ptr_eq(&g.neighbors, &snapshot.neighbors));
        drop(g);
        let origin = snapshot.plot_at(0, 0).unwrap();
        assert_eq!(
            snapshot.neighbor(origin, Direction::West),
            snapshot.plot_at(83, 0)
        );
    }

    #[test]
    fn hex_neighbors_symmetric_and_wrapping() {
        let g = HexGeometry::new(12, 8, true);
        for i in 0..g.plot_count() {
            let p = PlotId::from_index(i);
            for dir in Direction::ALL {
                if let Some(n) = g.neighbor(p, dir) {
                    assert_eq!(g.neighbor(n, dir.opposite()), Some(p));
                    assert_eq!(g.distance(p, n), 1);
                }
            }
        }
        // Verify radius 2 ring count for an interior hex is 1 + 6 + 12 = 19.
        let center = g.plot_at(5, 4).unwrap();
        let mut count = 0;
        g.for_each_in_radius(center, 2, |_, _| count += 1);
        assert_eq!(count, 19);
    }
}
