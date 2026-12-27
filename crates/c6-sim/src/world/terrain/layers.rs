//! Coastline layers for the Fractal and island scripts. Each overlay samples
//! the previous land table before recentering it. The mask is never shifted.
use super::{Edge, Fractal, MapScript, Relief, Relief::*, Script, SeaLevel, StockRng, rift};

pub(super) fn sea_level(kind: MapScript, level: SeaLevel, rng: &mut StockRng) -> (i32, i32) {
    let water = if kind == MapScript::IslandPlates {
        // No initial continent pass, and no first random sea-level draw.
        0
    } else {
        let (low, normal, high) = match kind {
            MapScript::Pangaea => (53, 58, 63),
            MapScript::Continents => (57, 62, 66),
            MapScript::Fractal => (59, 62, 68),
            MapScript::SplinteredFractal => (65, 72, 78),
            MapScript::SmallContinents => (64, 69, 74),
            MapScript::IslandPlates => unreachable!(),
        };
        match level {
            SeaLevel::Low => low,
            SeaLevel::Standard => normal,
            SeaLevel::High => high,
            SeaLevel::Random => low + 1 + rng.below((high - low) as u32) as i32,
        }
    };
    let shift = match kind {
        MapScript::Pangaea | MapScript::Continents | MapScript::Fractal => 0,
        _ => match level {
            SeaLevel::Low => -4,
            // Splintered Fractal raises this threshold on Standard, not High.
            SeaLevel::Standard if kind == MapScript::SplinteredFractal => 4,
            SeaLevel::High if kind != MapScript::SplinteredFractal => 4,
            SeaLevel::Random => rng.below(9) as i32 - 4,
            _ => 0,
        },
    };
    (water, shift)
}

pub(super) struct Heights {
    hills: [i32; 5],
    peaks: [i32; 6],
}

impl Heights {
    pub(super) fn new(
        hills: &Fractal,
        peaks: &Fractal,
        age: i32,
        extra: i32,
        quarter: bool,
    ) -> Self {
        // The Lua height calls truncate fractional percentiles. Island
        // Plates adds a quarter to the age before the subtractions.
        let lower = age + i32::from(quarter);
        let near = 91 - age - lower - extra;
        Self {
            hills: hills.thresholds([28 - lower, 28 + age, 72 - lower, 72 + age, near]),
            peaks: peaks.thresholds([near, 97 - lower - extra, 100, 99, 97, 95]),
        }
    }
    pub(super) fn relief(&self, hill: i32, peak: i32, ocean: bool) -> Relief {
        let [foot, summit, tip, high, mid, low] = self.peaks;
        let [a, b, c, d, pass] = self.hills;
        if ocean {
            // Isolated peaks use exact heights, not percentile bands.
            if peak == tip {
                Mountain
            } else if peak == high {
                Hills
            } else if peak == mid || peak == low {
                Flat
            } else {
                Ocean
            }
        } else if peak >= summit && hill < pass {
            Mountain
        } else if peak >= foot || (a..=b).contains(&hill) || (c..=d).contains(&hill) {
            Hills
        } else {
            Flat
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    Detached,
    Land,
    Water,
}

impl Script<'_> {
    pub(super) fn fractal(&self, rng: &mut StockRng) -> Vec<Relief> {
        let dims = (self.w, self.h);
        let mut plots = vec![Unset; self.w * self.h + 1];
        // The -1 guide grain clamps to maximum smoothing, equivalent
        // to grain zero. A guide is still created and consumes its rolls.
        let guide = Fractal::new(rng, dims, 0, 5, Edge::Free);
        let mut land = Fractal::new(rng, dims, 3, 5, Edge::Polar);
        land.rift(&guide);
        land.ridges(rng, 4, false, (1, 2));
        let [cut] = land.thresholds([self.water]);
        if self.kind == MapScript::Fractal {
            for (x, y, i) in self.columns() {
                plots[i] = if land.at(x, y) > cut { Flat } else { Ocean };
            }
            rift::center(&mut plots, self.w, self.h);
        } else {
            // Splintered Fractal creates a first generation of relief at
            // lower resolution. Only flat land excludes adjacent islands.
            let wrap = self.b.geometry().wrap_x();
            let mut hills = Fractal::new(rng, dims, 3, 5, Edge::Free);
            let mut peaks = Fractal::new(rng, dims, 3, 5, Edge::Free);
            hills.ridges(rng, 4, wrap, (1, 2));
            peaks.ridges(rng, 2, wrap, (6, 1));
            let heights = Heights::new(&hills, &peaks, self.age, 0, false);
            for (x, y, i) in self.columns() {
                plots[i + 1] = heights.relief(hills.at(x, y), peaks.at(x, y), land.at(x, y) <= cut);
            }
            rift::center(&mut plots, self.w, self.h);
            self.overlay(rng, &mut plots, Layer::Detached, 75, 3, 5);
            rift::center(&mut plots, self.w, self.h);
        }
        plots
    }

    pub(super) fn small_continents(&self, rng: &mut StockRng) -> Vec<Relief> {
        let n = self.w * self.h;
        let mut plots = vec![Unset; n + 1];
        let mut land = vec![false; n];
        loop {
            let mut field = Fractal::new(rng, (self.w, self.h), 3, 5, Edge::Polar);
            field.ridges(rng, 4, false, (1, 2));
            let [cut] = field.thresholds([self.water]);
            let mut total = 0;
            for (x, y, i) in self.columns() {
                land[i] = field.at(x, y) >= cut;
                plots[i] = if land[i] {
                    total += 1;
                    Flat
                } else {
                    Ocean
                };
            }
            // The shifted script table survives across attempts, while
            // area sizing uses the unshifted temporary world.
            rift::center(&mut plots, self.w, self.h);
            if self.largest(&mut land) as f64 <= total as f64 * 0.34 {
                break;
            }
        }
        self.overlay(rng, &mut plots, Layer::Detached, 85, 4, 6);
        self.overlay(rng, &mut plots, Layer::Detached, 95, 5, 6);
        plots
    }

    pub(super) fn island_plates(&self, rng: &mut StockRng) -> Vec<Relief> {
        let mut plots = vec![Ocean; self.w * self.h + 1];
        plots[0] = Unset;
        self.overlay(rng, &mut plots, Layer::Land, 65, 3, 6);
        self.overlay(rng, &mut plots, Layer::Land, 95, 4, 6);
        self.overlay(rng, &mut plots, Layer::Water, 90, 4, 6);
        plots
    }

    fn overlay(
        &self,
        rng: &mut StockRng,
        plots: &mut [Relief],
        kind: Layer,
        level: i32,
        grain: usize,
        exp: usize,
    ) {
        let edge = if self.b.geometry().wrap_x() {
            Edge::WrapX
        } else {
            Edge::Free
        };
        let field = Fractal::new(rng, (self.w, self.h), grain, exp, edge);
        let [cut] = field.thresholds([level + self.layer_shift]);
        let locations: Vec<_> = self
            .columns()
            .filter_map(|(x, y, i)| {
                if field.at(x, y) <= cut
                    || kind == Layer::Detached
                        && (plots[i] == Flat || self.adjacent(i).any(|q| plots[q] == Flat))
                {
                    return None;
                }
                // Layer output is one-based even where the exclusion check
                // used a zero-based plot index.
                Some(i + 1)
            })
            .collect();
        rift::center(plots, self.w, self.h);
        for i in locations {
            plots[i] = if kind == Layer::Water { Ocean } else { Flat };
        }
    }
}
