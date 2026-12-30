//! Stock scripts share the relief and biome passes. Coastlines come from
//! area rejection, rifting or successive overlays on the native lattice.
mod fractal;
mod layers;
mod rift;
mod stamp;
mod volcanoes;
use super::{MapOptions, MapScript, landscape::neighbors};
use crate::WorldMut;
use crate::state::Board;
use Relief::*;
use c6_core::{EntityId, PlotId, StockRng};
use c6_rules::Terrain;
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
    kind: MapScript,
    layer_shift: i32,
    temperature: Temperature,
    age: i32,
    water: i32,
}

impl<'a> Script<'a> {
    fn new(b: &'a Board, kind: MapScript, options: MapOptions, rng: &mut StockRng) -> Self {
        let temperature = match options.temperature {
            Temperature::Random => {
                [Temperature::Hot, Temperature::Temperate, Temperature::Cold][rng.draw_index(3)]
            }
            t => t,
        };
        let age = match (kind, options.world_age) {
            (MapScript::IslandPlates, WorldAge::New) => 3,
            (MapScript::IslandPlates, WorldAge::Standard) => 2,
            (MapScript::IslandPlates, WorldAge::Old) => 1,
            (MapScript::IslandPlates, WorldAge::Random) => 1 + rng.below(3) as i32,
            (_, WorldAge::New) => 5,
            (_, WorldAge::Standard) => 3,
            (_, WorldAge::Old) => 2,
            (_, WorldAge::Random) => 2 + rng.below(4) as i32,
        };
        let (water, layer_shift) = layers::sea_level(kind, options.sea_level, rng);
        Self {
            b,
            w: b.geometry().width() as usize,
            h: b.geometry().height() as usize,
            kind,
            layer_shift,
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
        match self.kind {
            MapScript::Pangaea | MapScript::Continents => self.mainland(rng),
            MapScript::Fractal | MapScript::SplinteredFractal => self.fractal(rng),
            MapScript::SmallContinents => self.small_continents(rng),
            MapScript::IslandPlates => self.island_plates(rng),
        }
    }

    fn mainland(&self, rng: &mut StockRng) -> Vec<Relief> {
        let pangaea = self.kind == MapScript::Pangaea;
        let dims = (self.w, self.h);
        let n = self.w * self.h;
        // The final slot is consulted by one-based script loops, including
        // the next retry's centering pass.
        let mut plots = vec![Unset; n + 1];
        let mut temporary = vec![false; n];
        loop {
            let grain = if (rng.below(7) < 4) == pangaea { 1 } else { 2 };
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
                let is_land = if pangaea {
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
            if !pangaea {
                rift::separate(&mut plots, self.w, self.h, rng);
            }
            // AreaBuilder reads the temporary board, not the subsequently
            // shifted and rifted plot table.
            let largest = self.largest(&mut temporary) as f64;
            if if pangaea {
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
        let islands = self.kind == MapScript::IslandPlates;
        let plate_factor = if self.kind == MapScript::SmallContinents {
            3
        } else {
            2
        };
        // RidgeBuilder takes the integer part of the plate count.
        // Island Plates passes age + 0.25 into this pass alone.
        let plates = 9
            * plate_factor
            * match age {
                1 | 2 => 3,
                3 if !islands => 4,
                _ => 6,
            }
            / 4;
        let (extra, weights) = match self.kind {
            MapScript::Pangaea => (4, (10, 1)),
            MapScript::Continents => (5, (10, 5)),
            MapScript::Fractal => (5, (10, 1)),
            MapScript::SplinteredFractal | MapScript::SmallContinents => (10, (10, 1)),
            MapScript::IslandPlates => (0, (5, 5)),
        };
        let mut hills = self.field(rng);
        let mut peaks = self.field(rng);
        for f in [&mut hills, &mut peaks] {
            f.ridges(rng, plates, self.b.geometry().wrap_x(), weights);
        }
        let heights = layers::Heights::new(&hills, &peaks, age, extra, islands);
        // Tectonics writes one plot past the height coordinates. Its
        // neighbor queries still use the original zero-based coordinates.
        for (x, y, i) in self.columns() {
            if plots[i + 1] != Ocean || self.kind == MapScript::Fractal {
                plots[i + 1] =
                    heights.relief(hills.at(x, y), peaks.at(x, y), plots[i + 1] == Ocean);
            }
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
        if self.kind == MapScript::Pangaea {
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
            let ratio = match self.kind {
                MapScript::Fractal | MapScript::SplinteredFractal => 11 + age * 2,
                MapScript::IslandPlates => 2 + age * 2,
                _ => 8 + age * 3,
            } as usize;
            let mut need = ((pool.len() + peaks) / ratio).saturating_sub(peaks) + 1;
            rng.shuffle_table(&mut pool);
            for p in pool {
                if self
                    .adjacent(p)
                    .filter(|&q| matches!(plots[q], Flat | Hills | Unset))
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
            if self.kind == MapScript::Pangaea
                && plots[i] == Mountain
                && self.adjacent(i).any(|q| plots[q] == Ocean)
            {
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
    let mut rng = world.state().rng().map;
    let script = Script::new(world.state().board(), kind, options, &mut rng);
    let (plots, bases) = script.generate(&mut rng);
    let age = script.age;
    world.set_map_rng(rng);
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
            compare(kind, expected);
        }
    }

    fn compare<const N: usize>(kind: MapScript, expected: [(u32, u32, u32); N]) {
        for (i, want) in expected.into_iter().enumerate() {
            let (w, h, wrap, seed) = match i {
                1 => (84, 54, true, 1),
                4 => (44, 26, true, 1),
                5 => (60, 38, false, 1),
                6 => (60, 38, true, 1),
                7 => (74, 46, true, 1),
                8 => (96, 60, true, 1),
                9 => (106, 66, true, 1),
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

    // Independent XP2 script runs through ApplyBaseTerrain with native
    // Fractal calls. Rows cover low/new/hot, default, high/old/cold,
    // all-random, each default wrapped size and a non-wrapping grid.
    #[test]
    fn fractal_matches_native_terrain_and_map_stream() {
        compare(
            MapScript::Fractal,
            [
                (1087973225, 311496874, 489469),
                (1131043416, 4205785098, 344205),
                (225706723, 3038238915, 259926),
                (2952896708, 3486867319, 489474),
                (1319705991, 3814370057, 341944),
                (1243518904, 3073344137, 48184),
                (2394305629, 1116506688, 342727),
                (2276660980, 4191228647, 343554),
                (1651459805, 2508937245, 345124),
                (2685943657, 3648305965, 345748),
            ],
        )
    }
    #[test]
    fn splintered_fractal_matches_native_terrain_and_map_stream() {
        compare(
            MapScript::SplinteredFractal,
            [
                (549369652, 4108591759, 510442),
                (1889947650, 2064642448, 365623),
                (2390210915, 255984727, 280866),
                (3242962658, 2915506833, 510336),
                (3409842790, 1656825025, 362816),
                (1568577390, 608364485, 54972),
                (2649660637, 3693376191, 363818),
                (1040056761, 3217316924, 364731),
                (1769182313, 4123238799, 366426),
                (1637529908, 1231027866, 367421),
            ],
        )
    }
    #[test]
    fn small_continents_matches_native_terrain_and_map_stream() {
        compare(
            MapScript::SmallContinents,
            [
                (2635559995, 999077932, 771483),
                (2597233344, 2792068709, 509724),
                (3057773374, 437022544, 398087),
                (575133436, 3103165854, 739065),
                (2624317354, 100316805, 506364),
                (3537938309, 2296223212, 72011),
                (959884589, 2468740935, 513954),
                (1220540348, 578360571, 515086),
                (1932402296, 1550381690, 517341),
                (560552035, 3037041657, 518216),
            ],
        )
    }
    #[test]
    fn island_plates_matches_native_terrain_and_map_stream() {
        compare(
            MapScript::IslandPlates,
            [
                (2629861163, 489862189, 510244),
                (601429738, 2639946835, 283702),
                (1592358331, 2691844007, 280786),
                (251903114, 3921699774, 510297),
                (3964988988, 2731664943, 280762),
                (1317528966, 4178704860, 69275),
                (344619758, 2104523093, 281772),
                (521863657, 2600083581, 282820),
                (1395791669, 1897683069, 284868),
                (2998265910, 2596079875, 285574),
            ],
        )
    }
}
