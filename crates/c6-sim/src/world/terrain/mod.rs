//! The two XP2 scripts share the relief and biome passes. They differ
//! in landmass rejection, rifting, coastal peaks and tectonic weights.
mod fractal;
mod rift;
mod stamp;
mod volcanoes;
use super::{MapOptions, MapScript, landscape::neighbors};
use Relief::*;
use c6_core::{EntityId, PlotId, StockRng};
use c6_rules::Terrain;
use c6_state::{Board, WorldMut};
use fractal::{Edge, Fractal};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WorldAge {
    New,
    #[default]
    Standard,
    Old,
    Random,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SeaLevel {
    Low,
    #[default]
    Standard,
    High,
    Random,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Temperature {
    Hot,
    #[default]
    Temperate,
    Cold,
    Random,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Relief {
    Ocean,
    Flat,
    Hills,
    Mountain,
    Unset,
}

struct Script<'a> {
    b: &'a Board,
    w: usize,
    h: usize,
    pangaea: bool,
    temperature: Temperature,
    age: i32,
    water: i32,
}

impl<'a> Script<'a> {
    fn new(b: &'a Board, kind: MapScript, options: MapOptions, rng: &mut StockRng) -> Self {
        let pangaea = kind == MapScript::Pangaea;
        let temperature = match options.temperature {
            Temperature::Random => {
                [Temperature::Hot, Temperature::Temperate, Temperature::Cold][rng.draw_index(3)]
            }
            t => t,
        };
        let age = match options.world_age {
            WorldAge::New => 5,
            WorldAge::Standard => 3,
            WorldAge::Old => 2,
            WorldAge::Random => 2 + rng.below(4) as i32,
        };
        let (low, normal, high) = if pangaea { (53, 58, 63) } else { (57, 62, 66) };
        let water = match options.sea_level {
            SeaLevel::Low => low,
            SeaLevel::Standard => normal,
            SeaLevel::High => high,
            SeaLevel::Random => low + 1 + rng.below((high - low) as u32) as i32,
        };
        Self {
            b,
            w: b.geometry().width() as usize,
            h: b.geometry().height() as usize,
            pangaea,
            temperature,
            age,
            water,
        }
    }
    fn columns(&self) -> impl Iterator<Item = (usize, usize, usize)> {
        (0..self.w).flat_map(move |x| (0..self.h).map(move |y| (x, y, y * self.w + x)))
    }
    fn adjacent(&self, i: usize) -> impl Iterator<Item = usize> {
        neighbors(self.b, PlotId::from_index(i)).map(|p| p.index())
    }
    fn largest(&self, land: &mut [bool]) -> usize {
        let mut largest = 0;
        let mut pending = Vec::new();
        for i in 0..land.len() {
            if !land[i] {
                continue;
            }
            pending.push(i);
            land[i] = false;
            let mut count = 0;
            while let Some(p) = pending.pop() {
                count += 1;
                for q in self.adjacent(p) {
                    if std::mem::take(&mut land[q]) {
                        pending.push(q);
                    }
                }
            }
            largest = largest.max(count);
        }
        largest
    }

    fn land(&self, rng: &mut StockRng) -> Vec<Relief> {
        let dims = (self.w, self.h);
        let n = self.w * self.h;
        // The final slot is consulted by one-based script loops, including
        // the next retry's centering pass.
        let mut plots = vec![Unset; n + 1];
        let mut temporary = vec![false; n];
        loop {
            let grain = if (rng.below(7) < 4) == self.pangaea {
                1
            } else {
                2
            };
            let r = rng.below(3) as usize;
            let guide = (r != 0).then(|| Fractal::new(rng, dims, r, 5, Edge::Free));
            let mut f = Fractal::new(rng, dims, grain, 5, Edge::Polar);
            if let Some(guide) = guide {
                f.rift(&guide);
            }
            // The scripts index a map-type table with a numeric map size.
            // The fallback here is always four plates.
            f.ridges(rng, 4, false, (1, 2));
            let [threshold] = f.thresholds([self.water]);
            let mut total = 0;
            for (x, y, i) in self.columns() {
                let height = f.at(x, y);
                let is_land = if self.pangaea {
                    height > threshold
                } else {
                    let depth = y.min(self.h - y - 1);
                    let buffer = self.h / 13;
                    depth > buffer
                        && height >= threshold
                        && (depth > buffer + self.h / 26
                            || rng.below((depth - buffer + 1) as u32) == 0)
                };
                temporary[i] = is_land;
                plots[i] = if is_land {
                    total += 1;
                    Flat
                } else {
                    Ocean
                };
            }
            if !self.pangaea {
                rift::separate(&mut plots, self.w, self.h, rng);
            }
            // AreaBuilder reads the temporary board, not the subsequently
            // shifted and rifted plot table.
            let largest = self.largest(&mut temporary) as f64;
            if if self.pangaea {
                largest >= total as f64 * 0.84
            } else {
                largest <= total as f64 * 0.64
            } {
                return plots;
            }
        }
    }
    fn field(&self, rng: &mut StockRng) -> Fractal {
        let edge = if self.b.geometry().wrap_x() {
            Edge::WrapX
        } else {
            Edge::Free
        };
        Fractal::new(rng, (self.w, self.h), 3, 6, edge)
    }
    fn relief(&self, rng: &mut StockRng) -> Vec<Relief> {
        let mut plots = self.land(rng);
        let age = self.age;
        let plates = match age {
            2 => 13,
            3 => 18,
            _ => 27,
        };
        let (extra, weights) = if self.pangaea {
            (4, (10, 1))
        } else {
            (5, (10, 5))
        };
        let mut hills = self.field(rng);
        let mut peaks = self.field(rng);
        for f in [&mut hills, &mut peaks] {
            f.ridges(rng, plates, self.b.geometry().wrap_x(), weights);
        }
        let near = 91 - age * 2 - extra;
        let [a, b, c, d, pass] = hills.thresholds([28 - age, 28 + age, 72 - age, 72 + age, near]);
        let [foot, summit] = peaks.thresholds([near, 97 - age - extra]);
        // Tectonics writes one plot past the height coordinates. Its
        // neighbor queries still use the original zero-based coordinates.
        for (x, y, i) in self.columns() {
            if plots[i + 1] == Ocean {
                continue;
            }
            let m = peaks.at(x, y);
            let h = hills.at(x, y);
            plots[i + 1] = if m >= summit && h < pass {
                Mountain
            } else if m >= foot || (a..=b).contains(&h) || (c..=d).contains(&h) {
                Hills
            } else {
                Flat
            };
        }
        for (_, _, i) in self.columns() {
            if plots[i + 1] == Mountain
                && self.adjacent(i).any(|q| plots[q] == Ocean)
                && rng.below(10) < 9
            {
                plots[i + 1] = Hills
            }
        }
        plots.pop();
        if self.pangaea {
            // The pole shift compares a Lua area object to an integer ID.
            rng.below(2);
        } else {
            let mut pool = Vec::new();
            let mut peaks = 0;
            for (_, _, i) in self.columns() {
                match plots[i] {
                    Ocean => (),
                    Mountain => peaks += 1,
                    _ => pool.push(i),
                }
            }
            let mut need =
                ((pool.len() + peaks) / (8 + age as usize * 3)).saturating_sub(peaks) + 1;
            rng.shuffle_table(&mut pool);
            for p in pool {
                if self
                    .adjacent(p)
                    .filter(|&q| matches!(plots[q], Flat | Hills))
                    .count()
                    == 6
                {
                    plots[p] = Mountain;
                    need -= 1;
                    if need == 0 {
                        break;
                    }
                }
            }
        }
        plots
    }

    fn generate(&self, rng: &mut StockRng) -> (Vec<Relief>, Vec<Terrain>) {
        let mut plots = self.relief(rng);
        let (sand_pct, plain_pct, snow, tundra, grass, sand_end) = match self.temperature {
            Temperature::Hot => (41, 56, 0.8 + 0.05, 0.65 + 0.1, 0.05, 0.6),
            Temperature::Cold => (9, 56, 0.8, 0.65 - 0.1 * 1.5, 0.05, 0.4),
            _ => (25, 50, 0.8, 0.65, 0.1, 0.5),
        };
        let desert = self.field(rng);
        let plains = self.field(rng);
        let variation = self.field(rng);
        let [dry] = desert.thresholds([100 - sand_pct]);
        let [plain] = plains.thresholds([100 - plain_pct]);
        let mut terrain = vec![Terrain::Ocean; plots.len()];
        let half = self.h as f64 / 2.0;
        for (x, y, i) in self.columns() {
            if plots[i] == Ocean {
                if self.adjacent(i).any(|q| plots[q] != Ocean) {
                    terrain[i] = Terrain::Coast;
                }
                continue;
            }
            if self.pangaea && plots[i] == Mountain && self.adjacent(i).any(|q| plots[q] == Ocean) {
                plots[i] = Hills;
            }
            let lat = (half - y as f64).abs() / half + f64::from(128 - variation.at(x, y)) / 1275.;
            terrain[i] = if lat >= snow {
                Terrain::Snow
            } else if lat >= tundra {
                Terrain::Tundra
            } else if lat < grass {
                Terrain::Grassland
            } else if (0.2..sand_end).contains(&lat) && desert.at(x, y) >= dry {
                Terrain::Desert
            } else if plains.at(x, y) >= plain {
                Terrain::Plains
            } else {
                Terrain::Grassland
            };
        }
        for _ in 0..3 {
            let mut extend = Vec::new();
            for (_, _, i) in self.columns() {
                if terrain[i] == Terrain::Ocean
                    && self.adjacent(i).any(|q| terrain[q] == Terrain::Coast)
                    && rng.below(4) == 0
                {
                    extend.push(i)
                }
            }
            for p in extend {
                terrain[p] = Terrain::Coast;
            }
        }
        (plots, terrain)
    }
}

pub(super) fn generate(
    world: &mut WorldMut<'_>,
    kind: MapScript,
    options: MapOptions,
    size: super::MapSize,
) -> (Vec<Terrain>, Vec<super::regions::Cut>, c6_core::BitSet) {
    let mut rng = *world.map_rng();
    let script = Script::new(world.state().board(), kind, options, &mut rng);
    let (plots, bases) = script.generate(&mut rng);
    let age = script.age;
    *world.map_rng() = rng;
    let mut hills = c6_core::BitSet::new(plots.len());
    for (i, (&p, &base)) in plots.iter().zip(&bases).enumerate() {
        let plot = PlotId::from_index(i);
        if p == Hills {
            hills.insert(i);
        }
        world.set_terrain(
            plot,
            if p == Mountain {
                Terrain::Mountain
            } else {
                base
            },
            p == Hills,
        );
    }
    let cuts = super::regions::preliminary(world.state().board());
    stamp::assign(world, super::MapSettings::stock(size));
    volcanoes::place(world, &bases, age);
    (bases, cuts, hills)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base_terrain_and_draws_match_stock_scripts_with_native_fractals() {
        // Run the local XP2 Lua scripts up to ApplyBaseTerrain, using
        // GameCore for all lattice and ridge draws. Hash the terrain IDs.
        for (kind, expected) in [
            (
                MapScript::Pangaea,
                [
                    (2972673846, 990255906, 489061),
                    (3842761071, 2055176117, 341836),
                    (1053408211, 1393053448, 259567),
                    (2589680240, 1293158231, 488994),
                    (1664067983, 733090515, 341430),
                    (3276733471, 3596752092, 47003),
                ],
            ),
            (
                MapScript::Continents,
                [
                    (263355244, 1480446028, 511739),
                    (329887982, 1649269196, 381931),
                    (149509939, 3121859058, 260053),
                    (4095437092, 3230792007, 491826),
                    (1996421614, 3453762705, 357360),
                    (3808036930, 171140100, 56787),
                ],
            ),
        ] {
            for (i, want) in expected.into_iter().enumerate() {
                let (w, h, wrap, seed) = match i {
                    1 => (84, 54, true, 1),
                    4 => (44, 26, true, 1),
                    5 => (60, 38, false, 1),
                    _ => (44, 26, true, 17),
                };
                let mut rng = StockRng::from_seed(seed);
                let b = Board::new(w, h, wrap, Terrain::Ocean);
                let options = match i {
                    0 => MapOptions {
                        temperature: Temperature::Hot,
                        world_age: WorldAge::New,
                        sea_level: SeaLevel::Low,
                        ..Default::default()
                    },
                    2 => MapOptions {
                        temperature: Temperature::Cold,
                        world_age: WorldAge::Old,
                        sea_level: SeaLevel::High,
                        ..Default::default()
                    },
                    3 => MapOptions {
                        temperature: Temperature::Random,
                        world_age: WorldAge::Random,
                        sea_level: SeaLevel::Random,
                        ..Default::default()
                    },
                    _ => MapOptions::default(),
                };
                let (plots, terrain) = Script::new(&b, kind, options, &mut rng).generate(&mut rng);
                let hash = terrain.into_iter().zip(plots).fold(0u32, |v, (t, p)| {
                    let base = match t {
                        Terrain::Grassland => 0,
                        Terrain::Plains => 3,
                        Terrain::Desert => 6,
                        Terrain::Tundra => 9,
                        Terrain::Snow => 12,
                        Terrain::Coast => 15,
                        Terrain::Ocean => 16,
                        _ => unreachable!(),
                    };
                    let id = base
                        + match p {
                            Mountain => 2,
                            Hills => 1,
                            _ => 0,
                        };
                    v.wrapping_mul(31).wrapping_add(id)
                });
                assert_eq!(
                    (hash, rng.seed(), rng.call_count()),
                    want,
                    "{kind:?} {options:?}"
                );
            }
        }
    }
}
