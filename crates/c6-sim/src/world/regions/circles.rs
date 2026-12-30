//! XP2 quantizes positions, distances and radii at each fixed-point
//! operation. The resulting equal-radius ties affect region boundaries.
use super::{Point, mesh::Triangle};
use crate::state::Board;

pub(super) fn mul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 8) as i32
}
pub(super) fn div(a: i32, b: i32) -> i32 {
    (i64::from(a) * 256 / i64::from(b)) as i32
}
fn fixed(f: f32) -> i32 {
    ((f * 256.).floor() as i64) as i32
}
fn root(q: i32) -> i32 {
    fixed((q as f32 / 256.).sqrt())
}

pub(super) fn radius_sq(p: Point) -> i32 {
    let x = p.x + p.y / 2;
    mul(x, x) + mul(mul(p.y, p.y), 192)
}

fn det([a, b, c]: [i32; 3], [u, v, w]: [i32; 3]) -> i32 {
    mul(a, v - w)
        .wrapping_add(mul(b, w - u))
        .wrapping_add(mul(c, u - v))
}

pub(super) fn circle(face: Triangle, ranged: bool) -> Option<(Point, i32)> {
    let origin = if ranged {
        let [a, b, c] = face;
        Point {
            x: a.x.min(b.x).min(c.x),
            y: a.y.min(b.y).min(c.y),
        }
    } else {
        Point { x: 0, y: 0 }
    };
    let local = face.map(|p| p - origin);
    let xx = local.map(|p| p.project() * 128);
    let yy = local.map(|p| p.y * 384);
    let norm = local.map(|p| p.norm() * 256);
    let denom = det(xx, yy);
    if denom == 0 {
        return None;
    }
    let u = div(det(norm, yy) >> 1, denom);
    let v = div(det(xx, norm) >> 1, denom);
    let offset = origin.scaled();
    let center = Point {
        x: offset.x + (u - v) / 3,
        y: offset.y + v * 2 / 3,
    };
    let terms = [0, 1, 2].map(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let minor = mul(yy[j], norm[k]).wrapping_sub(mul(yy[k], norm[j]));
        (xx[i] as f32 / 256.) * (minor as f32 / 256.)
    });
    let constant = fixed(terms[0] + terms[1] + terms[2]);
    let square = div(constant, denom)
        .wrapping_add(mul(u, u) / 3)
        .wrapping_add(mul(v, v));
    let radius = if square < 0 {
        let [a, b, c] = local;
        let [ab, bc, ca] = [b - a, c - b, a - c];
        let len = |p: Point| fixed((p.norm() as f32).sqrt());
        let sin = div(
            fixed(bc.cross(ca) as f32 * 2.5980761),
            mul(len(bc), len(ca)),
        );
        if sin == 0 {
            return None;
        }
        div(len(ab), sin * 2)
    } else {
        root(square)
    };
    Some((center, radius))
}

// Map the Q8 center to the plot used for the obstacle scan.
fn nearest(center: Point) -> (Point, Point) {
    let (x, y) = (center.x & 255, center.y & 255);
    let row = center.y >> 8;
    let mut column = (center.x >> 8) + (row >> 1);
    let (right, up) =
        if y < 85 && x > (256 - y) / 2 || x >= y && (85..170).contains(&y) && y < (512 - x) / 2 {
            (1, 0)
        } else if x < 85 && y > (256 - x) / 2 || x < y && x >= 85 && y < 170 && x < (512 - y) / 2 {
            (0, 1)
        } else if x > 128 || y > 128 {
            (1, 1)
        } else {
            (0, 0)
        };
    column += right + up * (row % 2);
    let plot = Point {
        x: column - ((row + up) >> 1),
        y: row + up,
    };
    (
        plot,
        Point {
            x: x - right * 256,
            y: y - up * 256,
        },
    )
}

pub(super) fn clearance(b: &Board, center: Point, mut radius: i32) -> i32 {
    let (p, offset) = nearest(center);
    let g = b.geometry();
    let mut x = 0;
    while x <= radius >> 8 {
        let mut y = 0;
        while y <= radius >> 8 {
            let range = (radius + 255) >> 8;
            for (dx, dy) in [(x, y), (x, -y), (-x, y), (-x, -y)] {
                let delta = Point { x: dx, y: dy };
                if delta.distance() > range {
                    continue;
                }
                let loc = Point {
                    x: p.x + dx,
                    y: p.y + dy,
                };
                if let Some(plot) = loc.plot(g, true)
                    && !b.is_passable_land(plot)
                {
                    let diff = (Point::at(g, plot) - p).scaled() - offset;
                    radius = radius.min(root(radius_sq(diff)));
                }
            }
            y += 1;
        }
        x += 1;
    }
    radius
}
