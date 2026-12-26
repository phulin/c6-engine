//! XP2 Pangaea and Continents use two resolutions of midpoint displacement.
//! Random draws follow the native x-major lattice, including unused edges.
use c6_core::StockRng;

pub(super) struct Fractal {
    width: usize,
    height: usize,
    xstep: usize,
    ystep: usize,
    cells: Vec<i32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Free,
    Polar,
    WrapX,
}

impl Fractal {
    pub(super) fn new(
        rng: &mut StockRng,
        dims: (usize, usize),
        grain: usize,
        exp: usize,
        edge: Edge,
    ) -> Self {
        let h = 1 << exp;
        let w = h * 2;
        let stride = h + 1;
        let mut cells = vec![0; (w + 1) * stride];
        let top = exp.saturating_sub(grain);
        for pass in (0..=top).rev() {
            let step = 1 << pass;
            match edge {
                Edge::Free => (),
                Edge::Polar => {
                    cells[..stride].fill(0);
                    cells[w * stride..].fill(0);
                    for column in cells.chunks_exact_mut(stride) {
                        column[0] = 0;
                        column[h] = 0;
                    }
                }
                Edge::WrapX => cells.copy_within(..stride, w * stride),
            }
            let range = 256 >> (top - pass);
            let end = w - usize::from(edge == Edge::WrapX);
            for x in (0..=end).step_by(step) {
                for y in (0..=h).step_by(step) {
                    let i = x * stride + y;
                    if pass == top {
                        cells[i] = rng.below(256) as i32;
                        continue;
                    }
                    let dx = (x & step) * stride;
                    let dy = y & step;
                    if dx + dy == 0 {
                        continue;
                    }
                    let mean = (cells[i - dx - dy]
                        + cells[i - dx + dy]
                        + cells[i + dx - dy]
                        + cells[i + dx + dy])
                        / 4;
                    cells[i] = (mean + rng.below(range) as i32 - range as i32 / 2).clamp(0, 255);
                }
            }
        }
        Self {
            width: w,
            height: h,
            xstep: w * 1000 / dims.0,
            ystep: h * 1000 / dims.1,
            cells,
        }
    }
    pub(super) fn rift(&mut self, guide: &Self) {
        let stride = self.height + 1;
        for y in 0..stride {
            let offset =
                (guide.cells[3 * self.width / 4 * stride + y] - 128) * self.width as i32 / 1024;
            for i in -15i32..=15 {
                let x = (offset + i).rem_euclid(self.width as i32) as usize;
                let p = x * stride + y;
                self.cells[p] = self.cells[p] * i.abs() / 16;
            }
        }
        self.cells.copy_within(..stride, self.width * stride);
    }
    pub(super) fn at(&self, x: usize, y: usize) -> i32 {
        let stride = self.height + 1;
        let (u, v) = (x * self.xstep, y * self.ystep);
        let p = u / 1000 * stride + v / 1000;
        let (dx, dy) = ((u % 1000) as i32, (v % 1000) as i32);
        let vertical = |i: usize| self.cells[i] * (1000 - dy) + self.cells[i + 1] * dy;
        (vertical(p) * (1000 - dx) + vertical(p + stride) * dx) / 1_000_000
    }
}
impl Fractal {
    pub(super) fn thresholds<const N: usize>(&self, levels: [i32; N]) -> [i32; N] {
        let mut below = [0; 256];
        for col in self.cells.chunks_exact(self.height + 1).take(self.width) {
            for &v in &col[..self.height] {
                below[v as usize] += 1;
            }
        }
        let mut total = 0;
        for count in &mut below {
            let n = *count;
            *count = total * 100 / (self.width * self.height) as i32;
            total += n;
        }
        levels.map(|level| {
            let target = level.clamp(0, 100);
            let (mut lo, mut hi) = (0, 255);
            let mut probe = target * 255 / 100;
            while lo != probe {
                if below[probe as usize] > target {
                    hi = probe
                } else {
                    lo = probe
                }
                probe = (hi + lo) / 2;
            }
            lo
        })
    }
    pub(super) fn ridges(
        &mut self,
        rng: &mut StockRng,
        n: usize,
        biased: bool,
        weights: (i32, i32),
    ) {
        let (w, h) = (self.width as u32, self.height as u32);
        let mut plates = Vec::with_capacity(n.max(3));
        for _ in 0..n.max(3) {
            let mut y = rng.below(h) as i32;
            let mut x = rng.below(w) as i32 - y / 2;
            let weakness = if rng.below(7) < 3 {
                0
            } else {
                rng.below(7) as i32 - 3
            };
            let dir = rng.below(6) as i32;
            let strength = if rng.below(8) < 4 {
                0
            } else {
                rng.below(8) as i32 - 4
            };
            while plates
                .iter()
                .any(|&(px, py, _, _, _)| distance(px - x, py - y) <= 6)
            {
                x = rng.below(w) as i32;
                y = rng.below(h) as i32;
            }
            plates.push((x, y, weakness, dir, strength));
        }
        for x in 0..self.width {
            for y in 0..self.height {
                let mut best = i32::MAX;
                let mut second = i32::MAX;
                for &(px, py, weakness, dir, strength) in &plates {
                    let dx = px - (x as i32 - y as i32 / 2);
                    let dy = py - y as i32;
                    let mut d = distance(dx, dy);
                    if biased {
                        d += weakness + rng.below(3) as i32;
                        if strength != 0 {
                            let angle = direction(dx, dy);
                            if angle == dir {
                                d -= strength
                            } else if angle == (dir + 3) % 6 {
                                d += strength
                            }
                        }
                        d = d.max(1);
                    }
                    second = second.min(best.max(d));
                    best = best.min(d);
                }
                let z = &mut self.cells[x * (self.height + 1) + y];
                *z = (best * 255 / second * weights.0 + *z * weights.1)
                    / (weights.0 + weights.1).max(1);
            }
        }
    }
}
fn distance(x: i32, y: i32) -> i32 {
    x.abs().max(y.abs()).max((x + y).abs())
}
// Compare the two possible maximum dot products in each quadrant.
// The sixth XP2 displacement repeats the fourth, so the northwest
// quadrant compares northeast against west. Scale 0.866025 and 0.5
// to integers to avoid projecting every plate onto every direction.
fn direction(dx: i32, dy: i32) -> i32 {
    let x = dx * 500_000;
    let y = dy * 866_025;
    match (x >= 0, y >= 0) {
        (true, true) if x == 0 && y == 0 => -1,
        (true, true) => {
            if y >= x {
                0
            } else {
                1
            }
        }
        (true, false) => {
            if -y > x {
                2
            } else {
                1
            }
        }
        (false, true) => {
            if y >= -3 * x {
                0
            } else {
                4
            }
        }
        (false, false) => {
            if y <= x {
                3
            } else {
                4
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn projection(dx: i32, dy: i32) -> i32 {
        let x = dx as f64;
        let y = dy as f64 * 0.866025;
        let mut best = 0.;
        let mut dir = -1;
        // The sixth XP2 displacement repeats the fourth.
        for (i, dot) in [x * 0.5 + y, x, x * 0.5 - y, -x * 0.5 - y, -x]
            .into_iter()
            .enumerate()
        {
            if dot > best {
                best = dot;
                dir = i as i32
            }
        }
        dir
    }

    #[test]
    fn projected_plate_directions_cover_the_largest_native_lattice() {
        for x in -160..=160 {
            for y in -64..=64 {
                assert_eq!(direction(x, y), projection(x, y));
            }
        }
    }

    #[test]
    fn native_fractal_lattice_rifts_percentiles_and_stream() {
        // XP2 GameCore::Fractal, sampled after each successive ridge pass.
        for (edge, expected) in [
            (
                Edge::Free,
                [
                    (2166062343, 152, 212, 3782779286, 2145),
                    (3291835009, 158, 208, 2210516172, 2171),
                    (4045448524, 163, 210, 2302530452, 10387),
                ],
            ),
            (
                Edge::WrapX,
                [
                    (3699760497, 155, 201, 437083601, 2112),
                    (3254143404, 157, 204, 968244511, 2138),
                    (2389104134, 157, 187, 2578159314, 10357),
                ],
            ),
            (
                Edge::Polar,
                [
                    (2287856174, 78, 152, 157612727, 4290),
                    (1990274658, 105, 167, 1139246654, 4313),
                    (928800480, 122, 167, 302275486, 12537),
                ],
            ),
        ] {
            let mut rng = StockRng::from_seed(17);
            let dims = (44, 26);
            let rift =
                (edge == Edge::Polar).then(|| Fractal::new(&mut rng, dims, 1, 5, Edge::Free));
            let mut map = Fractal::new(&mut rng, dims, 2, 5, edge);
            if let Some(r) = rift {
                map.rift(&r);
            }
            for (step, want) in expected.into_iter().enumerate() {
                if step != 0 {
                    map.ridges(&mut rng, 4, step == 2, (1, 2));
                }
                let hash = (0..44 * 26).fold(0u32, |v, i| {
                    v.wrapping_mul(31)
                        .wrapping_add(map.at(i % 44, i / 44) as u32)
                });
                let [a, b] = map.thresholds([58, 90]);
                assert_eq!((hash, a, b, rng.seed(), rng.call_count()), want)
            }
        }
    }
}
