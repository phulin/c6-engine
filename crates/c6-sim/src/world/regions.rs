//! Land regions used by operations, diplomacy and the camp lottery. Area size
//! follows map wrapping, while region expansion stops at the map seam.
mod circles;
mod cuts;
mod mesh;

use crate::WorldMut;
use crate::state::Board;
use c6_core::{EntityId, HexGeometry, PlotId};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
struct Point {
    x: i32,
    y: i32,
}

impl std::ops::Sub for Point {
    type Output = Self;
    fn sub(self, p: Self) -> Self {
        Self {
            x: self.x - p.x,
            y: self.y - p.y,
        }
    }
}
impl Point {
    fn at(g: &HexGeometry, p: PlotId) -> Self {
        let c = g.coord(p);
        Self {
            x: i32::from(c.x) - i32::from(c.y) / 2,
            y: i32::from(c.y),
        }
    }
    fn plot(self, g: &HexGeometry, wrap: bool) -> Option<PlotId> {
        if !(0..i32::from(g.height())).contains(&self.y) {
            return None;
        }
        let mut x = self.x + self.y / 2;
        let width = i32::from(g.width());
        if wrap && g.wrap_x() {
            x = x.rem_euclid(width);
        }
        if !(0..width).contains(&x) {
            return None;
        }
        g.plot_at(x as u16, self.y as u16)
    }
    fn project(self) -> i32 {
        self.x * 2 + self.y
    }
    fn dot(self, b: Self) -> f32 {
        (3 * self.project() * b.project() + 9 * self.y * b.y) as f32 * 0.25
    }
    fn norm(self) -> i32 {
        self.dot(self) as i32
    }
    fn cross(self, b: Self) -> i64 {
        i64::from(self.x) * i64::from(b.y) - i64::from(self.y) * i64::from(b.x)
    }
    fn distance(self) -> i32 {
        self.x.abs().max(self.y.abs()).max((self.x + self.y).abs())
    }
    fn scaled(self) -> Self {
        Self {
            x: self.x * 256,
            y: self.y * 256,
        }
    }
}

// A shared endpoint alone does not constitute a crossing.
fn interior(p: Point, a: Point, b: Point) -> bool {
    p != a
        && p != b
        && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
        && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
}

fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    let u = (b - a).cross(c - a);
    let v = (b - a).cross(d - a);
    let w = (d - c).cross(a - c);
    let z = (d - c).cross(b - c);
    (u.signum() * v.signum() < 0 && w.signum() * z.signum() < 0)
        || (u == 0 && interior(c, a, b))
        || (v == 0 && interior(d, a, b))
        || (w == 0 && interior(a, c, d))
        || (z == 0 && interior(b, c, d))
}

pub(super) struct Cut {
    a: Point,
    b: Point,
    cells: Vec<Point>,
}

impl Cut {
    fn new(a: Point, b: Point) -> Self {
        // Only the walk normalizes its direction. Stored lines keep the
        // triangle's ordered endpoints, even across the two map passes.
        let start = a.min(b);
        let delta = a.max(b) - start;
        let n = delta.distance();
        let (dx, dy) = (delta.x as f32 / n as f32, delta.y as f32 / n as f32);
        let (mut x, mut y) = (start.x as f32, start.y as f32);
        let mut cells = Vec::new();
        for _ in 0..n {
            x += dx;
            y += dy;
            let values = [x, y, -x - y];
            let mut r = values.map(f32::round);
            let sum = r[0] + r[1] + r[2];
            if sum != 0. {
                let errors = std::array::from_fn::<_, 3, _>(|k| (values[k] - r[k]) * sum.signum());
                let k = if errors[0] <= errors[1] && errors[0] <= errors[2] {
                    0
                } else if errors[1] <= errors[2] {
                    1
                } else {
                    2
                };
                r[k] -= sum;
            }
            let cell = Point {
                x: r[0] as i32,
                y: r[1] as i32,
            };
            if cells.last() != Some(&cell) {
                cells.push(cell);
            }
        }
        Self { a, b, cells }
    }
}

fn crossing(lines: &[Cut], from: Point, to: Point, src: bool, dst: bool) -> (bool, Option<usize>) {
    for (index, cut) in lines.iter().enumerate() {
        let both = match (
            src && cut.cells.contains(&from),
            dst && cut.cells.contains(&to),
        ) {
            (false, false) => continue,
            (true, true) => true,
            _ => false,
        };
        if intersects(cut.a, cut.b, from, to) {
            let on_line = |p: Point| (cut.b - cut.a).cross(p - cut.a) == 0;
            // A plot exactly on the cut belongs to the first region
            // entering it. It cannot then seed the far side.
            // RegionValid registers contact only when entering or
            // crossing a line from off it, with one flagged endpoint.
            let contact = (!both && !on_line(from)).then_some(index);
            return (on_line(to) && both == on_line(from), contact);
        }
        if both {
            return (true, None);
        }
    }
    (true, None)
}

struct Areas {
    land: Vec<bool>,
    area: Vec<usize>,
    sizes: Vec<usize>,
}

pub(super) struct Analysis {
    near: Vec<bool>,
    cuts: Vec<Cut>,
}

pub(super) fn preliminary(b: &Board) -> Vec<Cut> {
    analyze(b).cuts
}

fn areas(b: &Board) -> Areas {
    let g = b.geometry();
    let land: Vec<_> = (0..b.plot_count())
        .map(|i| b.is_passable_land(PlotId::from_index(i)))
        .collect();
    let mut area = vec![usize::MAX; land.len()];
    let mut queue = Vec::new();
    let mut sizes = Vec::new();
    for i in 0..land.len() {
        let start = PlotId::from_index(i);
        if !land[i] {
            continue;
        }
        if area[i] != usize::MAX {
            continue;
        }
        area[i] = sizes.len();
        queue.clear();
        queue.push(start);
        let mut head = 0;
        while head < queue.len() {
            for p in g.neighbors_raw(queue[head]) {
                if p.is_some() && land[p.index()] && area[p.index()] == usize::MAX {
                    area[p.index()] = sizes.len();
                    queue.push(p);
                }
            }
            head += 1;
        }
        sizes.push(queue.len());
    }
    Areas { land, area, sizes }
}

pub(super) fn analyze(b: &Board) -> Analysis {
    let g = b.geometry();
    let Areas { land, area, .. } = areas(b);
    let points = land
        .iter()
        .enumerate()
        .filter_map(|(i, &passable)| (!passable).then(|| Point::at(g, PlotId::from_index(i))))
        .collect();
    let faces = mesh::triangulate(points);
    let mut cuts = cuts::locate(b, &faces);
    let mut near = vec![false; land.len()];
    for line in &cuts {
        for &p in &line.cells {
            if let Some(id) = p.plot(g, false) {
                near[id.index()] = true;
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    cuts.retain(|line| {
        let mut first = None;
        for &c in &line.cells {
            if c == line.a || c == line.b {
                continue;
            }
            let Some(p) = c.plot(g, false) else {
                return false;
            };
            let id = area[p.index()];
            if first.is_some_and(|v| v != id) {
                return false;
            }
            first = Some(id);
        }
        seen.insert((line.a, line.b))
    });
    Analysis { near, cuts }
}

// Cut lines accumulate across script passes. Build regions on the finished
// map, with the proximity flags left by the last analysis.
pub(super) fn assign(world: &mut WorldMut<'_>, earlier: Vec<Cut>, analysis: Analysis) {
    let (labels, eligible, links) = partition(world.board(), earlier, analysis);
    world.set_linked_regions(labels, eligible, links);
}

fn partition(
    b: &Board,
    mut earlier: Vec<Cut>,
    Analysis { near, cuts }: Analysis,
) -> (Vec<u16>, Vec<bool>, Vec<[u16; 2]>) {
    let g = b.geometry();
    let Areas { land, area, sizes } = areas(b);
    let prior: std::collections::BTreeSet<_> =
        earlier.iter().map(|line| (line.a, line.b)).collect();
    earlier.extend(
        cuts.into_iter()
            .filter(|line| !prior.contains(&(line.a, line.b))),
    );
    let mut links = vec![[0u16; 2]; earlier.len()];
    let mut queue = Vec::new();
    let mut labels = vec![0; land.len()];
    let mut eligible = Vec::new();
    for i in 0..land.len() {
        if !land[i] || labels[i] != 0 {
            continue;
        }
        // Region::Builder allocates every passable region. The area
        // cutoff belongs to Manager::InitializeCampEvaluators alone.
        eligible.push(sizes[area[i]] > 10);
        let count = u16::try_from(eligible.len()).expect("map region limit");
        labels[i] = count;
        queue.clear();
        queue.push(PlotId::from_index(i));
        let mut head = 0;
        while head < queue.len() {
            let from = queue[head];
            head += 1;
            for p in g.neighbors_raw(from) {
                if p.is_none() || !land[p.index()] || labels[p.index()] == count {
                    continue;
                }
                let a = Point::at(g, from);
                let b = Point::at(g, p);
                if (a - b).distance() != 1 {
                    continue;
                }
                if near[p.index()] || near[from.index()] {
                    let (allowed, contact) =
                        crossing(&earlier, a, b, near[from.index()], near[p.index()]);
                    if let Some(i) = contact {
                        let pair = &mut links[i];
                        if pair[0] == 0 {
                            pair[0] = count;
                        } else if pair[0] != count && pair[1] == 0 {
                            pair[1] = count;
                        }
                    }
                    if !allowed {
                        continue;
                    }
                }
                if labels[p.index()] != 0 {
                    continue;
                }
                labels[p.index()] = count;
                queue.push(p);
            }
        }
    }
    links.retain(|pair| pair[1] != 0);
    (labels, eligible, links)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GameState;
    use c6_rules::Terrain;

    #[test]
    fn small_area_cutoff_uses_wrapped_area_but_regions_do_not_cross_the_seam() {
        let mut s = GameState::new(
            Board::new(10, 6, true, Terrain::Ocean),
            crate::GameSettings {
                seed: 0,
                turn_limit: 5,
                ..Default::default()
            },
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        for i in 0..5 {
            for p in [i * 10, i * 10 + 9] {
                w.set_terrain(PlotId::new(p), Terrain::Grassland, false);
            }
        }
        let (small, eligible, _) = partition(w.board(), vec![], analyze(w.board()));
        assert_eq!(small[0], 1);
        assert_eq!(small[9], 2);
        assert_eq!(small[1], 0);
        assert!(eligible.iter().all(|&v| !v));
        w.set_terrain(PlotId::new(50), Terrain::Grassland, false);
        let (regions, eligible, _) = partition(w.board(), vec![], analyze(w.board()));
        assert!(eligible.iter().all(|&v| v));
        assert_eq!(regions.iter().filter(|&&id| id != 0).count(), 11);
        assert_ne!(regions[0], regions[9]);
    }

    #[test]
    fn cocircular_faces_keep_separate_nodes_and_stable_diagonals() {
        let p = |x, y| Point { x, y };
        let vertices = vec![p(0, 4), p(4, 0), p(8, 0), p(8, 4), p(4, 8), p(0, 8)];
        let faces = mesh::triangulate(vertices);
        assert_eq!(faces.len(), 4);
        for f in faces {
            assert_eq!(circles::circle(f, false), Some((p(1024, 1024), 1773)));
        }
    }

    #[test]
    fn cut_tiles_enter_from_one_side_but_cannot_seed_the_other() {
        let p = |x, y| Point { x, y };
        let cuts = [Cut::new(p(0, 2), p(4, 2))];
        assert_eq!(
            crossing(&cuts, p(2, 1), p(2, 2), false, true),
            (true, Some(0))
        );
        assert_eq!(
            crossing(&cuts, p(2, 2), p(2, 3), true, false),
            (false, None)
        );
        assert_eq!(crossing(&cuts, p(2, 2), p(3, 2), true, true), (true, None));
    }
}
