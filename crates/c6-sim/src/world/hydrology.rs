//! XP2 river, lake and coastal cliff passes. Rivers run between corners,
//! so their six flow headings differ from the board's neighbor directions.
use super::{
    MapScript, MapSettings, MapSize,
    landscape::{areas, neighbors},
};
use crate::WorldMut;
use crate::state::Board;
use c6_core::{
    BitSet,
    Direction::{self, *},
    EntityId, PlotId, StockRng,
};
use c6_rules::{Feature, Terrain};

type Bank = (PlotId, u32, u8);

/// The source density limit uses the area of the plot on which each
/// edge is stored, even when the other bank belongs to another area.
struct Drainage {
    area: Vec<usize>,
    counts: Vec<(usize, usize)>,
    marked: BitSet,
    banks: Vec<Bank>,
}

impl Drainage {
    fn new(w: &mut WorldMut<'_>) -> Self {
        let n = w.state().board().plot_count();
        let mut area = vec![0; n];
        let mut counts = Vec::new();
        for basin in areas(w.state().board()) {
            let first = PlotId::from_index(basin[0]);
            if w.state().board().terrain(first).is_water() {
                if basin.len() <= 9 {
                    for i in basin {
                        w.set_feature(PlotId::from_index(i), Feature::Lake);
                    }
                }
                continue;
            }
            for &i in &basin {
                area[i] = counts.len();
            }
            counts.push((0, basin.len()));
        }
        w.recompute_fresh_water();
        Self {
            area,
            counts,
            marked: BitSet::new(n),
            banks: Vec::new(),
        }
    }

    fn rivers(&mut self, w: &mut WorldMut<'_>, rng: &mut StockRng) {
        let mut next_id = 0;
        for pass in 0..4 {
            let (fresh, sea) = if pass < 2 { (4, 3) } else { (2, 1) };
            for i in 0..self.area.len() {
                let p = PlotId::from_index(i);
                let b = w.state().board();
                if b.terrain(p).is_water() {
                    continue;
                }
                let (edges, plots) = self.counts[self.area[i]];
                if (pass == 0 || pass == 2) && !(b.is_hills(p) || b.terrain(p) == Terrain::Mountain)
                    || pass == 1
                        && (neighbors(b, p).any(|q| b.terrain(q).is_water()) || rng.below(8) != 0)
                    || pass >= 2 && edges * 12 >= plots + 12
                {
                    continue;
                }
                let g = b.geometry();
                // Neither cliffs nor natural wonders exist in either script yet.
                if g.neighborhood(p, fresh)
                    .any(|q| b.is_passable_land(q) && b.has_fresh_water(q))
                    || g.neighborhood(p, sea).any(|q| b.terrain(q).is_water())
                {
                    continue;
                }
                let mut corners = [
                    Some(p),
                    g.neighbor(p, NorthEast),
                    g.neighbor(p, NorthWest),
                    g.neighbor(p, West),
                ];
                rng.shuffle(&mut corners);
                if let Some(start) = corners.into_iter().flatten().find(|&s| {
                    !b.terrain(s).is_water()
                        && [East, SouthEast]
                            .into_iter()
                            .all(|d| g.neighbor(s, d).is_none_or(|q| !b.terrain(q).is_water()))
                }) {
                    if !self.marked.contains(start.index()) {
                        self.trace(w, rng, start, next_id);
                    }
                    next_id += 1;
                }
            }
        }
    }

    fn edge(&mut self, w: &mut WorldMut<'_>, p: PlotId, d: Direction, id: u32) {
        let b = w.state().board();
        if !b.has_river_edge(p, d) {
            self.counts[self.area[p.index()]].0 += 1;
        }
        self.banks.push((p, id, d.bit()));
        if let Some(q) = b.geometry().neighbor(p, d) {
            self.banks.push((q, id, d.opposite().bit()));
        }
        w.set_river(p, d);
    }

    fn trace(&mut self, w: &mut WorldMut<'_>, rng: &mut StockRng, mut corner: PlotId, id: u32) {
        let mut initial = None;
        let mut previous = None;
        loop {
            let b = w.state().board();
            let Some(flow) = heading(b, rng, corner, previous, initial) else {
                // The script patches a northeast course at the north rim.
                if initial == Some(1) {
                    self.edge(w, corner, SouthEast, id);
                    self.edge(w, corner, East, id);
                }
                break;
            };
            initial.get_or_insert(flow);
            previous = Some(flow);
            let g = b.geometry();
            let origin = match flow {
                2 => g.neighbor(corner, East),
                3 => g.neighbor(corner, SouthWest),
                _ => Some(corner),
            };
            let Some(p) = origin else { break };
            self.marked.insert(p.index());
            self.edge(w, p, [East, SouthEast, SouthWest][flow % 3], id);
            let Some(next) = downstream(w.state().board(), p, flow) else {
                break;
            };
            corner = next;
        }
    }
}

// Flow index clockwise from north. Both north and northwest evaluate
// the northwest plot, drawing separate jitter for each encounter.
fn heading(
    b: &Board,
    rng: &mut StockRng,
    p: PlotId,
    last: Option<usize>,
    first: Option<usize>,
) -> Option<usize> {
    [NorthWest, NorthEast, East, SouthWest, West, NorthWest]
        .into_iter()
        .enumerate()
        .filter(|&(i, _)| {
            first != Some((i + 3) % 6) && last.is_none_or(|k| matches!(k.abs_diff(i), 1 | 5))
        })
        .filter_map(|(i, d)| b.geometry().neighbor(p, d).map(|q| (i, q)))
        .map(|(i, q)| {
            let weight = slope(b, q) + rng.below(10);
            (weight * if first == Some(i) { 11 } else { 12 }, i)
        })
        .min()
        .map(|(_, i)| i)
}

fn slope(b: &Board, p: PlotId) -> u32 {
    let elevation = |q| match b.terrain(q) {
        Terrain::Mountain => 4,
        _ if b.is_hills(q) => 3,
        t if t.is_water() => 1,
        _ => 2,
    };
    let mut value = 20 * elevation(p);
    for q in b.geometry().neighbors_raw(p) {
        if q.is_none() {
            value += 40;
        } else {
            value +=
                elevation(q) + 4 * u32::from(b.terrain(q) == Terrain::Desert && !b.is_hills(q));
        }
    }
    value
}

/// Stop at the first shoreline or existing edge incident to the new vertex.
fn downstream(b: &Board, p: PlotId, flow: usize) -> Option<PlotId> {
    let neighbor = |d| b.geometry().neighbor(p, d);
    let probe = neighbor([NorthEast, East, SouthEast, SouthEast, SouthWest, West][flow])?;
    if b.terrain(probe).is_water() || b.terrain(p).is_water() {
        return None;
    }
    let clear = |p, d| !b.has_river_edge(p, d);
    let open = match flow {
        0 => clear(probe, SouthWest) && clear(probe, SouthEast),
        1 => clear(p, East) && clear(probe, SouthWest),
        2 => clear(p, SouthEast) && clear(neighbor(SouthWest)?, East),
        3 => clear(p, SouthEast) && clear(neighbor(East)?, SouthWest),
        4 => clear(probe, East) && clear(p, SouthWest),
        _ => clear(probe, SouthEast) && clear(probe, East),
    };
    open.then_some(if matches!(flow, 0 | 5) { probe } else { p })
}

fn lake_site(b: &Board, p: PlotId) -> bool {
    !b.terrain(p).is_water()
        && !b.has_any_river(p)
        && b.feature(p) != Feature::Volcano
        && !neighbors(b, p).any(|q| b.terrain(q).is_water() || b.has_any_river(q))
}

fn lakes(w: &mut WorldMut<'_>, rng: &mut StockRng, mut quota: u8) {
    for i in 0..w.state().board().plot_count() {
        let p = PlotId::from_index(i);
        let b = w.state().board();
        if !lake_site(b, p) || rng.below(40) != 0 {
            continue;
        }
        // Test all neighbors before converting any of them. New basins
        // cannot touch old ones and never exceed seven connected tiles.
        let mut tiles = [p; 7];
        let mut size = 1;
        if quota > 0 {
            for q in neighbors(b, p) {
                if lake_site(b, q) && rng.below(3 + size as u32) < 3 {
                    tiles[size] = q;
                    size += 1;
                }
            }
            if size >= 4 {
                quota -= 1;
            }
        }
        for &q in &tiles[..size] {
            w.set_terrain(q, Terrain::Coast, false);
            w.set_feature(q, Feature::Lake);
        }
    }
}

pub(super) fn generate(w: &mut WorldMut<'_>, size: MapSize, script: MapScript) -> Vec<Bank> {
    let mut rng = w.state().rng().map;
    let mut basin = Drainage::new(w);
    basin.rivers(w, &mut rng);
    let count = MapSettings::stock(size).continents;
    lakes(
        w,
        &mut rng,
        match script {
            MapScript::Pangaea => (3 * count).div_ceil(2),
            MapScript::IslandPlates => count.div_ceil(2),
            _ => count,
        },
    );
    w.set_map_rng(rng);
    basin.banks
}

pub(super) fn cliffs(w: &mut WorldMut<'_>, original_hills: &BitSet) {
    let b = w.state().board();
    // IsAdjacentToRiver's global x/y lookup resolves to plot zero.
    if b.has_any_river(PlotId::new(0)) {
        return;
    }
    for region in areas(b) {
        let b = w.state().board();
        let first = PlotId::from_index(region[0]);
        if region.len() < 2 || !b.is_passable_land(first) {
            continue;
        }
        // Coastal statistics are captured at area recalculation before ice.
        if !region.iter().copied().map(PlotId::from_index).any(|p| {
            !b.is_hills(p)
                && neighbors(b, p).any(|q| b.terrain(q).is_water() && b.feature(q) != Feature::Lake)
        }) {
            continue;
        }
        for i in region {
            if !original_hills.contains(i) {
                continue;
            }
            let p = PlotId::from_index(i);
            let b = w.state().board();
            if !b.is_coastal_land(p)
                || neighbors(b, p).any(|q| b.feature(q) == Feature::Ice || b.has_any_river(q))
            {
                continue;
            }
            for d in Direction::ALL {
                let b = w.state().board();
                if b.geometry()
                    .neighbor(p, d)
                    .is_some_and(|q| b.terrain(q).is_water())
                {
                    w.set_cliff(p, d);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
