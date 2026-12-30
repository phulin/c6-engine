//! Gathering Storm ResourceGenerator.
use super::{MapScript, MapSize, StartPosition, rank};
use crate::WorldMut;
use crate::state::{Board, GameState};
use c6_core::{EntityId, PlotId, ResourceKind, StockRng};
use c6_rules::{CompiledRules, Feature, ResourceClass, Terrain, resources::Distribution};

#[derive(Clone, Copy)]
struct Site {
    terrain: Terrain,
    hills: bool,
    feature: Feature,
    touches_land: bool,
}

impl Site {
    fn read(s: &GameState, p: PlotId) -> Option<Self> {
        let b = s.board();
        if b.resource(p).is_some()
            || b.natural_wonder(p).is_some()
            || s.city_at_plot(p).is_some()
            || s.players()
                .iter()
                .any(|(_, player)| player.start_plot == Some(p))
        {
            return None;
        }
        let mut touches_land = false;
        for n in b
            .geometry()
            .neighbors_raw(p)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if b.landmark(n).is_some_and(|w| w.no_resource) {
                return None;
            }
            touches_land |= !b.terrain(n).is_water();
        }
        Some(Self {
            terrain: b.terrain(p),
            hills: b.is_hills(p),
            feature: b.feature(p),
            touches_land,
        })
    }

    fn allows(self, res: Distribution) -> bool {
        (self.feature != Feature::Lake || res.lake_eligible)
            && (!res.adjacent_to_land || self.touches_land)
            && res.allows(self.terrain, self.hills, self.feature)
    }
}
pub fn can_place_resource(s: &GameState, p: PlotId, res: Distribution) -> bool {
    Site::read(s, p).is_some_and(|site| site.allows(res))
}

struct Candidates {
    /// Terrain, feature, and neighbor restrictions stay fixed throughout
    /// placement. Clear a cell's entire mask once a resource is allocated.
    masks: Vec<u64>,
    near_ice: Vec<bool>,
    continents: Vec<Vec<PlotId>>,
    columns: Vec<PlotId>,
    coast: usize,
}

fn bit(kind: ResourceKind) -> u64 {
    1u64 << kind.index()
}

impl Candidates {
    fn new(r: &CompiledRules, s: &GameState) -> Self {
        let b = s.board();
        let g = b.geometry();
        let n = b.plot_count();
        let mut masks = vec![0; n];
        let mut near_ice = vec![false; n];
        let mut coast = 0;
        let mut continents = Vec::new();
        let mut by_site = [None; Terrain::COUNT * 4 * Feature::COUNT];
        for i in 0..n {
            let p = PlotId::from_index(i);
            let id = b.continent(p) as usize;
            if id != 0 {
                if id > continents.len() {
                    continents.resize_with(id, Vec::new);
                }
                continents[id - 1].push(p);
            }
            // Counts include all coast, even sites ineligible for placement.
            near_ice[i] = neighbors(b, p).any(|q| b.feature(q) == Feature::Ice);
            coast += usize::from(!near_ice[i] && b.terrain(p) == Terrain::Coast);
            if let Some(site) = Site::read(s, p) {
                let k = site.terrain as usize
                    + Terrain::COUNT
                        * (site.hills as usize
                            + 2 * site.touches_land as usize
                            + 4 * site.feature as usize);
                masks[i] = *by_site[k].get_or_insert_with(|| {
                    r.distribution
                        .iter()
                        .filter(|&&d| site.allows(d))
                        .fold(0, |mask, d| mask | bit(d.kind))
                });
            }
        }
        continents.retain(|v| !v.is_empty());
        let columns = (0..g.width())
            .flat_map(|x| (0..g.height()).map(move |y| g.plot_at(x, y).unwrap()))
            .collect();
        Self {
            masks,
            near_ice,
            continents,
            columns,
            coast,
        }
    }
}
fn neighbors(b: &Board, p: PlotId) -> impl Iterator<Item = PlotId> {
    b.geometry()
        .neighbors_raw(p)
        .into_iter()
        .filter_map(PlotId::into_option)
}

fn adjacent(b: &Board, p: PlotId) -> usize {
    neighbors(b, p).filter(|&q| b.resource(q).is_some()).count()
}

fn pool(r: &CompiledRules, class: ResourceClass, sea: bool) -> Vec<Distribution> {
    r.distribution
        .iter()
        .copied()
        .filter(|d| {
            r.resource(d.kind).class == class
                && if sea {
                    d.sea_frequency > 0
                } else {
                    d.frequency > 0
                }
        })
        .collect()
}

fn scored(
    w: &mut WorldMut<'_>,
    masks: &mut [u64],
    plots: &[PlotId],
    kind: ResourceKind,
    number: usize,
    divisor: f64,
    ice: Option<&[bool]>,
    sparse: bool,
) {
    let mut scores = Vec::new();
    for &p in plots {
        if masks[p.index()] & bit(kind) == 0 || ice.is_some_and(|x| x[p.index()]) {
            continue;
        }
        let count = adjacent(w.state().board(), p);
        let score = 500. / ((count + 1) as f64 * divisor) + f64::from(w.map_rng().below(100));
        if !sparse || count <= 1 {
            scores.push((p, score));
        }
    }
    rank(&mut scores);
    for (p, _) in scores.into_iter().take(number) {
        w.set_resource(p, kind);
        masks[p.index()] = 0;
    }
}

const STANDARD: f64 = 30.;
const LUXURY: f64 = 19.33;
const STRATEGIC: f64 = 21.7;

fn land_luxuries(r: &CompiledRules, w: &mut WorldMut<'_>, c: &mut Candidates, target: f64) {
    let mut lux = pool(r, ResourceClass::Luxury, false);
    w.map_rng().shuffle_table(&mut lux);
    for plots in &c.continents {
        let number = (target / 100. * plots.len() as f64 * LUXURY / 100. / 4.) as usize;
        let mut index = 0;
        for _ in 0..4 {
            if lux.is_empty() {
                return;
            }
            // After removal the script still advances the index, skipping
            // the resource which just moved into the vacated slot.
            let d = lux.remove(index);
            scored(
                w,
                &mut c.masks,
                plots,
                d.kind,
                number.max(1),
                3.75,
                Some(&c.near_ice),
                true,
            );
            index += 1;
            if index >= lux.len() {
                index = 0;
            }
        }
    }
}
fn land_strategics(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    c: &mut Candidates,
    target: f64,
    mode: StartPosition,
) {
    let mut types = pool(r, ResourceClass::Strategic, false);
    let total = types.iter().map(|d| u32::from(d.frequency)).sum::<u32>() as f64;
    // Resource_Distribution assigns seven average weights at every supported
    // continent count. The shuffle consumes a draw even for the final weight.
    // Balanced instead uses one average weight per continent.
    let count = if mode == StartPosition::Balanced {
        c.continents.len()
    } else {
        7
    };
    let mut buffer = [1.0; 8];
    let weights = &mut buffer[..count.min(8)];
    if (1..=8).contains(&c.continents.len()) {
        w.map_rng().shuffle_table(weights);
    } else {
        weights.fill(0.0);
    }
    for (index, plots) in c.continents.iter().enumerate() {
        let weight = weights.get(index).copied().unwrap_or(0.0);
        w.map_rng().shuffle_table(&mut types);
        // NumEntries indexes the resource table with 1..7, not the selected
        // resource IDs. All seven rows are bonuses with no strategic entries.
        let mut order: Vec<_> = types.iter().map(|d| (d, 0)).collect();
        rank(&mut order);
        let occurrences = plots.len() as f64 * (target / 100.) * (STRATEGIC / 100.);
        for (d, _) in order {
            let number = (occurrences * (f64::from(d.frequency) / total) * weight) as usize;
            scored(
                w,
                &mut c.masks,
                plots,
                d.kind,
                number.max(1),
                if target > STANDARD {
                    20.
                } else if target < STANDARD {
                    10.
                } else {
                    15.
                },
                None,
                true,
            );
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResourceAbundance {
    Sparse,
    #[default]
    Standard,
    Abundant,
    Random,
}
impl ResourceAbundance {
    fn target(self, rng: &mut StockRng) -> f64 {
        match self {
            Self::Sparse => STANDARD - 3.,
            Self::Standard => STANDARD,
            Self::Abundant => STANDARD + 3.,
            Self::Random => STANDARD + f64::from(rng.below(9)) - 4.,
        }
    }
}

fn sea_luxuries(stock: Option<(MapSize, MapScript)>) -> usize {
    // Resource_SeaLuxuries. Missing map size selects the first column.
    match stock {
        None => 1,
        Some((size, MapScript::Pangaea | MapScript::Fractal)) => [1, 1, 1, 2, 2, 2][size as usize],
        Some((size, MapScript::IslandPlates)) => [2, 2, 3, 3, 4, 4][size as usize],
        Some((
            size,
            MapScript::Continents | MapScript::SmallContinents | MapScript::SplinteredFractal,
        )) => [1, 2, 2, 2, 3, 3][size as usize],
    }
}

fn water(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    c: &mut Candidates,
    target: f64,
    class: ResourceClass,
    count: usize,
) {
    let mut types = pool(r, class, true);
    w.map_rng().shuffle_table(&mut types);
    let lux = class == ResourceClass::Luxury;
    let mut odd = count % 2 != 0;
    let per_band = count.div_ceil(2);
    let (share, scale) = if lux { (LUXURY, 2.) } else { (STRATEGIC, 12.) };
    let occurrences = target / 100. * c.coast as f64 * share / 100. / per_band as f64 / scale;
    let divisor = if target > STANDARD {
        1.5
    } else if target == STANDARD {
        3.
    } else if lux {
        4.
    } else {
        2.5
    };
    let limit = (15. * occurrences + 300.) as u32;
    let threshold = 85. + 5. * occurrences;
    let g = w.state().board().geometry().clone();
    let equator = f64::from(g.height()) / 2.;
    for (min, max) in [(35.1, 100.), (0., 35.)] {
        for i in 0..per_band {
            let Some(&d) = types.get(i) else {
                return;
            };
            let multiplier = if lux { f64::from(d.sea_frequency) } else { 1. };
            let mut placed = 0;
            for &p in &c.columns {
                if placed as f64 > occurrences * multiplier {
                    break;
                }
                if c.masks[p.index()] & bit(d.kind) == 0
                    || c.near_ice[p.index()]
                    || !w.state().board().terrain(p).is_water()
                {
                    continue;
                }
                let latitude = (equator - f64::from(g.coord(p).y)).abs() / equator * 100.;
                if latitude <= min || latitude >= max {
                    continue;
                }
                let roll = w.map_rng().below(limit);
                let neighbors = adjacent(w.state().board(), p);
                if f64::from(roll) / ((neighbors + 1) as f64 * divisor) * multiplier < threshold {
                    continue;
                }
                w.set_resource(p, d.kind);
                c.masks[p.index()] = 0;
                if placed == 0 {
                    // The first successful odd entry remains in both bands.
                    // Other successful entries consume the front of the pool.
                    if odd {
                        odd = false;
                    } else {
                        types.remove(0);
                    }
                }
                placed += 1;
            }
        }
    }
}

fn bonuses(r: &CompiledRules, w: &mut WorldMut<'_>, c: &mut Candidates, target: f64, sea: bool) {
    let mut types = pool(r, ResourceClass::Bonus, sea);
    w.map_rng().shuffle_table(&mut types);
    let mut mask = 0u64;
    let mut total = 0.;
    let frequency = |d: &Distribution| f64::from(if sea { d.sea_frequency } else { d.frequency });
    for d in &types {
        mask |= bit(d.kind);
        total += frequency(d);
    }
    let mut valid = 0;
    let mut entries = [0i32; 64];
    for &eligible in &c.masks {
        let mut available = eligible & mask;
        if available != 0 {
            valid += 1;
        }
        while available != 0 {
            entries[available.trailing_zeros() as usize] += 1;
            available &= available - 1;
        }
    }
    // XP2 looks up candidate counts by the one-based position in the
    // shuffled array, indexing the zero-based Resource table. These first
    // rows are in distribution order and are independent of the shuffle.
    let mut order: Vec<_> = types
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let count = r
                .distribution
                .get(i + 1)
                .map_or(0, |v| entries[v.kind.index()]);
            (d, -count)
        })
        .collect();
    rank(&mut order);
    let occurrences = target / 100. * valid as f64 * (100. - STRATEGIC - LUXURY) / 100. / total
        * if sea { 1.25 } else { 1. };
    for (d, _) in order {
        scored(
            w,
            &mut c.masks,
            &c.columns,
            d.kind,
            (occurrences * frequency(d)) as usize,
            1.1,
            None,
            false,
        );
    }
}

fn remove_duplicates(r: &CompiledRules, w: &mut WorldMut<'_>, columns: &[PlotId]) {
    for &p in columns {
        let b = w.state().board();
        let Some(k) = b.resource(p) else {
            continue;
        };
        if r.resource(k).class == ResourceClass::Bonus
            && neighbors(b, p)
                .filter(|&q| b.resource(q) == Some(k))
                .nth(1)
                .is_some()
        {
            w.set_resource(p, ResourceKind::NONE);
        }
    }
}

pub(super) fn place(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    stock: Option<(MapSize, MapScript)>,
    abundance: ResourceAbundance,
    mode: StartPosition,
) {
    let mut c = Candidates::new(r, w.state());
    let target = abundance.target(w.map_rng());
    land_luxuries(r, w, &mut c, target);
    water(
        r,
        w,
        &mut c,
        target,
        ResourceClass::Luxury,
        sea_luxuries(stock),
    );
    // Fractal and Splintered Fractal omit the start setting in the
    // resource pass. Their starting plot pass still receives it.
    let distribution = match stock {
        Some((_, MapScript::Fractal | MapScript::SplinteredFractal)) => StartPosition::Standard,
        _ => mode,
    };
    land_strategics(r, w, &mut c, target, distribution);
    water(r, w, &mut c, target, ResourceClass::Strategic, 1);
    bonuses(r, w, &mut c, target, false);
    bonuses(r, w, &mut c, target, true);
    remove_duplicates(r, w, &c.columns);
}

#[cfg(test)]
mod tests;
