//! Form the Voronoi graph dual to the obstacle mesh. Collapse broad
//! connections before picking the triangle side that cuts each narrow pass.
use super::{
    Cut, Point,
    circles::{self, div, mul, radius_sq},
    mesh::Triangle,
};
use crate::state::Board;

#[derive(Default)]
struct Links {
    adjacent: Vec<usize>,
    pairs: Vec<[usize; 2]>,
    region: bool,
    removed: bool,
}

struct Node {
    center: Point,
    radius: i32,
    links: Links,
}

fn sides([a, b, c]: Triangle) -> [[Point; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}

fn graph(b: &Board, faces: &[Triangle]) -> Vec<Node> {
    let g = b.geometry();
    let ranged = g.width() > 106 || g.height() >= 67;
    let mut nodes = Vec::<Node>::new();
    let mut edges = Vec::with_capacity(faces.len() * 3);
    let mut owner = Vec::with_capacity(faces.len());
    for (i, &face) in faces.iter().enumerate() {
        // A later face can still find the edges of a rejected triangle.
        // Its unassigned dual cell reads as zero on the first pass.
        for [p, q] in sides(face) {
            if (p - q).norm() != 3 {
                edges.push((p.min(q), p.max(q), i));
            }
        }
        let Some((center, radius)) = circles::circle(face, ranged) else {
            owner.push(None);
            continue;
        };
        // XP2 compares the center distance strictly against Q8(0.001).
        // That threshold truncates to zero, even for coincident centers.
        let id = nodes.len();
        nodes.push(Node {
            center,
            radius,
            links: Links::default(),
        });
        owner.push(Some(id));
    }
    // Preserve face order even when two neighboring faces share a center.
    edges.sort_unstable();
    let mut links = Vec::new();
    for pair in edges.windows(2) {
        let [(a, b, i), (p, q, j)] = [pair[0], pair[1]];
        if a == p && b == q && owner[j].is_some_and(|id| owner[i].unwrap_or(0) != id) {
            links.push((j, i));
        }
    }
    links.sort_unstable();
    for (i, j) in links {
        let (a, b) = (owner[i].unwrap(), owner[j].unwrap_or(0));
        nodes[a].links.adjacent.push(b);
        nodes[b].links.adjacent.push(a);
    }
    for n in &mut nodes {
        if n.links.adjacent.is_empty() {
            n.links.removed = true;
        } else {
            n.radius = circles::clearance(b, n.center, n.radius);
        }
    }
    nodes
}

fn prune(nodes: &mut [Node]) {
    for small in [false, true] {
        loop {
            let mut changed = false;
            for i in 0..nodes.len() {
                let n = &nodes[i];
                if n.links.removed {
                    continue;
                }
                let &[j] = n.links.adjacent.as_slice() else {
                    continue;
                };
                if n.radius < if small { 384 } else { nodes[j].radius } {
                    nodes[i].links.removed = true;
                    nodes[j].links.adjacent.retain(|&k| k != i);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    // The vertical term alone exceeds the threshold for |dy| > 2r.
    // Keep the original quantized comparison for every possible competitor.
    let mut rows: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.links.removed)
        .map(|(i, n)| (n.center.y, i))
        .collect();
    rows.sort_unstable();
    for &(_, i) in &rows {
        let n = &nodes[i];
        let r = mul(n.radius, n.radius) * 3;
        nodes[i].links.region = n.links.adjacent.len() != 2
            || r > 12 * 256 && {
                let span = n.radius.abs() * 2;
                let start = rows.partition_point(|&(y, _)| y < n.center.y - span);
                !rows[start..]
                    .iter()
                    .take_while(|&&(y, _)| y <= n.center.y + span)
                    .any(|&(_, j)| {
                        let other = &nodes[j];
                        if other.radius < n.radius {
                            return false;
                        }
                        let d = n.center - other.center;
                        let x = d.x + d.y / 2;
                        let distance = mul(x, x) * 3 + mul(mul(d.y, d.y), 576);
                        distance > 0 && distance <= r
                    })
            };
    }
}

fn mark_passes(nodes: &mut [Node]) {
    for i in 0..nodes.len() {
        if !nodes[i].links.region {
            continue;
        }
        for k in 0..nodes[i].links.adjacent.len() {
            let mut min = i;
            let mut prev = i;
            let mut j = nodes[i].links.adjacent[k];
            while !nodes[j].links.region {
                if nodes[j].radius <= nodes[min].radius {
                    min = j;
                }
                let links = &nodes[j].links.adjacent;
                (prev, j) = (j, links[usize::from(links[0] == prev)]);
            }
            if j <= i {
                continue;
            }
            if nodes[j].radius < nodes[min].radius {
                min = j;
            }
            nodes[min].links.pairs.push([i, j]);
            for end in [i, j] {
                if end != min && !nodes[end].links.adjacent.contains(&min) {
                    nodes[end].links.adjacent.push(min);
                    nodes[min].links.adjacent.push(end);
                }
            }
        }
    }
}

// The XP2 graph log is registered during triangulation. The merge pass
// runs even with logging disabled when the registered file object exists.
fn merge(nodes: &mut [Node]) {
    let mut order: Vec<_> = (0..nodes.len())
        .filter(|&i| !nodes[i].links.pairs.is_empty())
        .collect();
    order.sort_by_key(|&i| std::cmp::Reverse(nodes[i].radius));
    let mut pass: Vec<_> = nodes.iter().map(|n| !n.links.pairs.is_empty()).collect();
    for i in order {
        let r = nodes[i].radius;
        let mut k = 0;
        while let Some(&[a, b]) = nodes[i].links.pairs.get(k) {
            let (u, v) = (nodes[a].radius, nodes[b].radius);
            let narrow = if i == a {
                r < mul(v, if v < u { 230 } else { 217 })
            } else if i == b {
                r < mul(u, if u < v { 230 } else { 217 })
            } else {
                r < mul(u.min(v), 230) && r < mul(u.max(v), 217)
            };
            if (pass[a] && u > r) || (pass[b] && v > r) || narrow {
                k += 1;
                continue;
            }
            let (from, to) = if u < v { (a, b) } else { (b, a) };
            nodes[from].links.pairs.clear();
            pass[from] = false;
            for n in &mut *nodes {
                n.links.pairs.retain_mut(|pair| {
                    if pair.contains(&from) {
                        if pair.contains(&to) {
                            return false;
                        }
                        let idx = usize::from(pair[1] == from);
                        pair[idx] = to;
                    }
                    true
                });
            }
            if from == i {
                break;
            }
            if nodes[i].links.pairs.is_empty() {
                // A pass can also be an endpoint of another pass. Deleting
                // the cell removes those incident pairs as well.
                pass[i] = false;
                for n in &mut *nodes {
                    n.links.pairs.retain(|pair| !pair.contains(&i));
                }
                break;
            }
        }
    }
}

fn contains([a, b, c]: Triangle, p: Point) -> bool {
    let offset = p - a.scaled();
    let det = (b - a).cross(c - a);
    let u = offset.cross(c - a) / det;
    let v = (b - a).cross(offset) / det;
    u >= 0 && v >= 0 && u + v <= 256
}

/// Visit faces in the original order. A center on a shared edge belongs
/// to the first matching face, even when truncation admits both sides.
fn containing(faces: &[Triangle], nodes: &[Node]) -> Vec<Option<usize>> {
    let mut rows: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.links.pairs.is_empty())
        .map(|(i, n)| (n.center.y, i))
        .collect();
    rows.sort_unstable();
    let mut result = vec![None; nodes.len()];
    for (index, &face) in faces.iter().enumerate() {
        let [a, b, c] = face.map(|p| p.y);
        let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
        // The exact barycentric weights sum to 256. Truncating u and v
        // can admit u or v > -1 and 256-u-v > -2. At most two weights
        // can be negative, so three row spans cover all rounding slack.
        let pad = (hi - lo) * 3;
        let start = rows.partition_point(|&(y, _)| y < lo * 256 - pad);
        for &(_, i) in rows[start..]
            .iter()
            .take_while(|&&(y, _)| y <= hi * 256 + pad)
        {
            if result[i].is_none() && contains(face, nodes[i].center) {
                result[i] = Some(index);
            }
        }
    }
    result
}

fn crosses(p: Point, q: Point, [a, b]: [Point; 2]) -> bool {
    let a = a.scaled();
    let b = b.scaled();
    // Both mixed-coordinate onSegment overloads compare the second
    // endpoint as (y,y), then bound the projected x and axial y.
    let on_segment = |r: Point, a: Point, b: Point| {
        r != a
            && (r.x, r.y) != (b.y, b.y)
            && (a.project().min(b.project())..=a.project().max(b.project())).contains(&r.project())
            && (a.y.min(b.y)..=a.y.max(b.y)).contains(&r.y)
    };
    let diff = q - p;
    let orient = |r: Point| mul(diff.project(), (r - q).y) - mul((r - q).project(), diff.y);
    let (u, v) = (orient(a), orient(b));
    let (w, z) = ((b - a).cross(p - a), (b - a).cross(q - a));
    u.signum() * v.signum() < 0 && w.signum() * z.signum() < 0
        || u == 0 && on_segment(a, p, q)
        || v == 0 && on_segment(b, p, q)
        || w == 0 && on_segment(p, a, b)
        || z == 0 && on_segment(q, a, b)
}

fn line_distance(p: Point, [a, b]: [Point; 2]) -> i32 {
    let edge = (b - a).scaled();
    let numerator =
        mul(p.x + p.y / 2, edge.y) - mul(p.y, edge.project() / 2) - (a.cross(b) * 256) as i32;
    div(mul(mul(numerator, numerator), 192), radius_sq(edge))
}

pub(super) fn locate(b: &Board, faces: &[Triangle]) -> Vec<Cut> {
    let mut nodes = graph(b, faces);
    prune(&mut nodes);
    mark_passes(&mut nodes);
    merge(&mut nodes);
    let mut cuts = Vec::new();
    for (n, index) in nodes.iter().zip(containing(faces, &nodes)) {
        let Some(index) = index else {
            continue;
        };
        let face = faces[index];
        let p = n.center;
        let sides = sides(face);
        let mut selected = None;
        for pair in &n.links.pairs {
            for &index in pair {
                let q = nodes[index].center;
                if let Some(&[a, b]) = sides.iter().find(|&&side| crosses(p, q, side)) {
                    let len = (a - b).norm() / 3;
                    if len >= 2 && selected.is_none_or(|(d, _, _)| len < d) {
                        selected = Some((len, a, b));
                    }
                }
                if selected.is_none() || n.links.region && q == p {
                    selected = sides
                        .map(|[a, b]| (line_distance(p, [a, b]), a, b))
                        .into_iter()
                        .min_by_key(|v| v.0)
                        .map(|(v, a, b)| (v >> 8, a, b));
                }
            }
            if let Some((d, a, b)) = selected
                && d >= 0
            {
                cuts.push(Cut::new(a, b));
            }
        }
    }
    cuts
}

#[test]
fn mixed_coordinates_accept_the_asymmetric_shared_endpoint() {
    let p = |x, y| Point { x, y };
    assert!(crosses(
        p(0, 1).scaled(),
        p(2, 1).scaled(),
        [p(2, 1), p(2, 3)]
    ));
}

#[test]
fn row_index_preserves_truncated_weights_and_first_face_ties() {
    let p = |x, y| Point { x, y };
    let faces = [
        [p(0, 0), p(6, 0), p(0, 6)],
        [p(6, 6), p(6, 0), p(0, 6)],
        [p(1, 14), p(0, 0), p(5, 1)],
    ];
    let mut nodes = Vec::new();
    for y in [-12, -5, -1, 0, 1, 255, 768, 1536, 1539, 3584, 3588, 3600] {
        for x in -8..=1550 {
            let mut links = Links::default();
            links.pairs.push([0, 1]);
            nodes.push(Node {
                center: p(x, y),
                links,
                radius: 0,
            });
        }
    }
    for (index, node) in containing(&faces, &nodes).into_iter().zip(&nodes) {
        assert_eq!(
            index,
            faces.iter().position(|&f| contains(f, node.center)),
            "{:?}",
            node.center
        );
    }
}
