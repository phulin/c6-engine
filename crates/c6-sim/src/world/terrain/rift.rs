//! Continents moves the sparsest strips to the seams, then separates the
//! two sides of a broken northward line by three columns and two rows.
use super::{Relief, Relief::Ocean};
use c6_core::StockRng;

fn seam(counts: &[usize], radius: usize) -> usize {
    let n = counts.len();
    (0..n)
        .min_by_key(|&i| {
            (0..=radius * 2)
                .map(|j| counts[(n + i + j - radius) % n])
                .sum::<usize>()
        })
        .unwrap()
}

pub(super) fn center(plots: &mut [Relief], w: usize, h: usize) {
    let mut cols = vec![0; w];
    let mut rows = vec![0; h];
    // Counts start at one but the translated table starts at zero.
    for (i, &p) in plots[1..].iter().enumerate() {
        if p != Ocean {
            cols[i % w] += 1;
            rows[i / w] += 1
        }
    }
    let dx = seam(&cols, w / 10);
    let dy = seam(&rows, h / 15);
    if dx != 0 || dy != 0 {
        let original = plots.to_vec();
        for (i, plot) in plots.iter_mut().enumerate() {
            *plot = original[(i / w + dy) % h * w + (i % w + dx) % w];
        }
    }
}

pub(super) fn separate(plots: &mut [Relief], width: usize, height: usize, rng: &mut StockRng) {
    center(plots, width, height);
    let (w, h) = (width as i32, height as i32);
    let east = rng.below(2) == 0;
    let sign = if east { 1 } else { -1 };
    let mut x = w / 2 - sign * (h / 8);
    let limit = w / 2 + sign * (h / 8);
    let mut y = 0;
    let mut borders = vec![(x - 1, x + 1); height];
    let mut carve = |x: i32, y: i32| {
        if let Some(p) = plots.get_mut((y * w + x + 1) as usize) {
            *p = Ocean;
        }
    };
    carve(x, y);
    // Primary and return segments both gain latitude. A transverse
    // segment modifies only one endpoint of the preceding row.
    enum Segment {
        Primary,
        Return,
        Across,
    }
    use Segment::*;
    let mut direction = Primary;
    while y < h - 1 {
        let divisor = match direction {
            Primary => 8,
            Return => 11,
            Across => 14,
        };
        let len = rng.below((h / divisor).max(1) as u32 + 1);
        let next = if sign * (x - limit) >= 0 {
            Return
        } else {
            match direction {
                Primary => {
                    if rng.below(2) == 1 && f64::from(y) > f64::from(h) * 0.28 {
                        Across
                    } else {
                        Return
                    }
                }
                Return => {
                    if rng.below(4) == 2 {
                        Across
                    } else {
                        Primary
                    }
                }
                Across => {
                    if rng.below(3) == 1 {
                        Return
                    } else {
                        Primary
                    }
                }
            }
        };
        for _ in 0..len {
            if matches!(direction, Across) {
                x += sign;
                if y > 0 {
                    let range = &mut borders[y as usize - 1];
                    if east {
                        range.1 = x + 1
                    } else {
                        range.0 = x - 1
                    }
                }
            } else {
                if y == h - 1 {
                    break;
                }
                let right = matches!(direction, Primary) == east;
                x = (x + y % 2 - i32::from(!right)).rem_euclid(w);
                borders[y as usize] = (x - 1, x + 1);
                y += 1;
            }
            carve(x, y);
        }
        direction = next;
    }
    borders[height - 1] = (x - 1, x + 1);
    // Read and write in the Lua traversal order. The one-based rift
    // intentionally leaves the zeroth plot unchanged on stock dimensions.
    for side in [-1, 1] {
        let rise = -side * sign * 2;
        for row in 2..h {
            let y = if rise > 0 { h - 1 - row } else { row };
            let (west, east) = borders[y as usize];
            let span = if side < 0 { 3..=west } else { east..=w - 4 };
            for x in span {
                let i = y * w + x + 1;
                let dest = (i + rise * w + side * 3) as usize;
                if dest < plots.len() && (i as usize) < plots.len() {
                    plots[dest] = plots[i as usize];
                }
            }
        }
    }
    for y in 0..h {
        let (west, east) = borders[y as usize];
        let span = if y < 2 || y + 2 >= h {
            if (y < 2) == (sign > 0) {
                0..=west
            } else {
                east..=w - 1
            }
        } else {
            borders[(y - sign * 2) as usize].0 - 2..=borders[(y + sign * 2) as usize].1 + 2
        };
        for x in span {
            if let Some(p) = plots.get_mut((y * w + x + 1) as usize) {
                *p = Ocean
            }
        }
    }
}
