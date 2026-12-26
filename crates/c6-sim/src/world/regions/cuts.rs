//! Form the Voronoi graph dual to the obstacle mesh. Collapse broad
//! connections before picking the triangle side that cuts each narrow pass.
use super::{
    Cut, Point,
    circles::{self, div, mul, radius_sq},
    interior,
    mesh::Triangle,
};
use c6_state::Board;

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
        let Some((center, radius)) = circles::circle(face, ranged) else {
            owner.push(usize::MAX);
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
        owner.push(id);
        for [p, q] in sides(face) {
            if (p - q).norm() != 3 {
                edges.push((p.min(q), p.max(q), i));
            }
        }
    }
    // Preserve face order even when two neighboring faces share a center.
    edges.sort_unstable();
    let mut links = Vec::new();
    for pair in edges.windows(2) {
        let [(a, b, i), (p, q, j)] = [pair[0], pair[1]];
        if a == p && b == q && owner[i] != owner[j] {
            links.push((j, i));
        }
    }
    links.sort_unstable();
    for (i, j) in links {
        let (a, b) = (owner[i], owner[j]);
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
    for i in 0..nodes.len() {
        let n = &nodes[i];
        if n.links.removed {
            continue;
        }
        let r = mul(n.radius, n.radius) * 3;
        let peak = r > 12 * 256
            && !nodes.iter().any(|other| {
                if other.links.removed || other.radius < n.radius {
                    return false;
                }
                let d = n.center - other.center;
                let x = d.x + d.y / 2;
                let distance = mul(x, x) * 3 + mul(mul(d.y, d.y), 576);
                distance > 0 && distance <= r
            });
        nodes[i].links.region = n.links.adjacent.len() != 2 || peak;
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

fn containing(faces: &[Triangle], p: Point) -> Option<Triangle> {
    faces.iter().copied().find(|&[a, b, c]| {
        let offset = p - a.scaled();
        let det = (b - a).cross(c - a);
        let u = offset.cross(c - a) / det;
        let v = (b - a).cross(offset) / det;
        u >= 0 && v >= 0 && u + v <= 256
    })
}

fn crosses(p: Point, q: Point, [a, b]: [Point; 2]) -> bool {
    let a = a.scaled();
    let b = b.scaled();
    let diff = q - p;
    let orient = |r: Point| mul(diff.project(), (r - q).y) - mul((r - q).project(), diff.y);
    let (u, v) = (orient(a), orient(b));
    let (w, z) = ((b - a).cross(p - a), (b - a).cross(q - a));
    u.signum() * v.signum() < 0 && w.signum() * z.signum() < 0
        || u == 0 && interior(a, p, q)
        || v == 0 && interior(b, p, q)
        || w == 0 && interior(p, a, b)
        || z == 0 && interior(q, a, b)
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
    for n in &nodes {
        if n.links.pairs.is_empty() {
            continue;
        }
        let p = n.center;
        let Some(face) = containing(faces, p) else {
            continue;
        };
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
