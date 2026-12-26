//! Delaunay triangles of water and impassable hex centers. The first side
//! and traversal order determine how ties between possible cuts are broken.
use super::{Point, intersects};
use std::ops::Range;

pub(super) type Triangle = [Point; 3];

fn in_circle(a: Point, b: Point, c: Point, d: Point) -> bool {
    // Single-precision determinant, with the stock strict cocircular tie.
    let [x, y, z] = [a, b, c].map(|p| (p - d).project() as f32);
    let [u, v, w] = [a, b, c].map(|p| (p.y - d.y) as f32);
    let [m, n, o] = [a, b, c].map(|p| (p.norm() - d.norm()) as f32);
    x * v * o + y * w * m + z * u * n - x * n * w - y * o * u - z * m * v > 0.
}

struct Mesh {
    points: Vec<Point>,
    // Incident edges in vertex order. The flag records edge direction.
    incident: Vec<Vec<(usize, bool)>>,
}

impl Mesh {
    fn link(&mut self, a: usize, b: usize) {
        for (i, j, forward) in [(a, b, true), (b, a, false)] {
            let edges = &mut self.incident[i];
            let slot = edges.partition_point(|&(k, _)| k < j);
            edges.insert(slot, (j, forward));
        }
    }

    fn candidate(&mut self, base: [usize; 2], side: usize, split: usize) -> Option<usize> {
        let [a, b] = base.map(|i| self.points[i]);
        let pivot = base[side];
        let start = self.points[pivot];
        let axis = self.points[base[1 - side]] - start;
        loop {
            let mut best = [(f32::NEG_INFINITY, usize::MAX); 2];
            for &(k, _) in &self.incident[pivot] {
                if (k >= split) != (side == 1) {
                    continue;
                }
                let p = self.points[k];
                if (b - a).cross(p - a) <= 0 {
                    continue;
                }
                let delta = p - start;
                let cos = axis.dot(delta) / (delta.norm() as f32).sqrt();
                if cos > best[0].0 {
                    best[1] = best[0];
                    best[0] = (cos, k);
                } else if cos > best[1].0 {
                    best[1] = (cos, k);
                }
            }
            let [(_, i), (_, j)] = best;
            if i == usize::MAX {
                return None;
            }
            if j == usize::MAX || !in_circle(a, b, self.points[i], self.points[j]) {
                return Some(i);
            }
            // The edge fails the empty-circle test. Removing it invalidates
            // every face using it. Filter those faces once at the end.
            self.incident[pivot].retain(|&(q, _)| q != i);
            self.incident[i].retain(|&(q, _)| q != pivot);
        }
    }

    fn bottom(&self, left: Range<usize>, right: Range<usize>) -> Option<[usize; 2]> {
        let key = |i: usize| (self.points[i].y, self.points[i].x);
        let [l, r] = [left, right].map(|range| {
            let mut v: Vec<_> = range.collect();
            v.sort_unstable_by_key(|&i| key(i));
            v
        });
        let (mut i, mut j) = (0, 0);
        loop {
            let a = self.points[l[i]];
            let b = self.points[r[j]];
            let top = a.y.max(b.y);
            // At least one endpoint of any crossing edge lies at or
            // below the higher base endpoint. Inspect it from that end,
            // including ties for collinear edges along the bottom row.
            let blocked = [&l, &r].into_iter().any(|row| {
                row.iter()
                    .take_while(|&&u| self.points[u].y <= top)
                    .any(|&u| {
                        let c = self.points[u];
                        self.incident[u].iter().any(|&(v, _)| {
                            let d = self.points[v];
                            (c.y, u) < (d.y, v) && d.y >= a.y.min(b.y) && intersects(a, b, c, d)
                        })
                    })
            });
            #[cfg(test)]
            assert_eq!(
                blocked,
                l.iter().chain(&r).any(|&u| self.incident[u]
                    .iter()
                    .any(|&(v, _)| u < v && intersects(a, b, self.points[u], self.points[v])))
            );
            if !blocked {
                return Some([l[i], r[j]]);
            }
            match (l.get(i + 1), r.get(j + 1)) {
                (None, None) => return None,
                (Some(&x), Some(&y)) if key(x) < key(y) => i += 1,
                (_, Some(_)) => j += 1,
                _ => i += 1,
            }
        }
    }

    fn stitch(&mut self, left: Range<usize>, right: Range<usize>, out: &mut Vec<[usize; 3]>) {
        let split = right.start;
        let Some(mut base) = self.bottom(left, right) else {
            return;
        };
        self.link(base[0], base[1]);
        loop {
            let r = self.candidate(base, 1, split);
            let l = self.candidate(base, 0, split);
            let (side, k) = match (l, r) {
                (None, None) => break,
                (Some(i), None) => (0, i),
                (None, Some(j)) => (1, j),
                (Some(i), Some(j)) => {
                    let [a, b] = base.map(|id| self.points[id]);
                    if in_circle(a, b, self.points[j], self.points[i]) {
                        (0, i)
                    } else {
                        (1, j)
                    }
                }
            };
            let old = base[side];
            let opposite = base[1 - side];
            let forward = self.incident[old].contains(&(k, true));
            out.push(if forward {
                [old, k, opposite]
            } else {
                [k, old, opposite]
            });
            base[side] = k;
            self.link(base[0], base[1]);
        }
    }
}

pub(super) fn triangulate(mut points: Vec<Point>) -> Vec<Triangle> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    points.sort_unstable_by_key(|p| (p.project(), p.y));
    let mut mesh = Mesh {
        points,
        incident: vec![Vec::new(); n],
    };
    let mut spans = Vec::new();
    let mut a = 0;
    while a < n {
        // Pairs at the ends absorb remainders. This fixes the diagonals of
        // cocircular point sets without perturbing any coordinates.
        let size = if (a == 0 && n % 3 == 1) || n - a == 2 {
            2
        } else {
            3
        };
        let mut faces = Vec::new();
        mesh.link(a, a + 1);
        if size == 3 {
            mesh.link(a + 1, a + 2);
            let [u, v, w] = [a, a + 1, a + 2].map(|i| mesh.points[i]);
            if (v - u).cross(w - u) != 0 {
                faces.push([a, a + 1, a + 2]);
                mesh.link(a + 2, a);
            }
        }
        spans.push((a..a + size, faces));
        a += size;
    }
    while spans.len() > 1 {
        let mut run = spans.into_iter();
        spans = Vec::with_capacity(run.len().div_ceil(2));
        while let Some((mut range, mut faces)) = run.next() {
            if let Some((right, tail)) = run.next() {
                mesh.stitch(range.clone(), right.clone(), &mut faces);
                range.end = right.end;
                faces.extend(tail);
            }
            spans.push((range, faces));
        }
    }
    spans
        .pop()
        .expect("nonempty triangulation")
        .1
        .into_iter()
        .filter_map(|ids| {
            let mut long = 0;
            let mut skip = true;
            for k in 0..3 {
                let i = ids[k];
                let j = ids[(k + 1) % 3];
                if !mesh.incident[i].iter().any(|&(q, _)| q == j) {
                    return None;
                }
                match (mesh.points[i] - mesh.points[j]).norm() {
                    3 => {}
                    9 => long += 1,
                    _ => skip = false,
                }
            }
            (!skip || long > 1).then(|| ids.map(|i| mesh.points[i]))
        })
        .collect()
}
