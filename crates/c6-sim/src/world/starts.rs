//! XP2 start positions. Regions depend on the pre-bias fertility field.
//! Only after the major lottery do the final major starts penalize minors.
mod balance;
mod bias;
pub use balance::StartPosition;
mod fertility;
mod placement;
mod region;
use super::{MapScript, MapSettings, MapSize, landscape::neighbors};
use crate::WorldMut;
use crate::state::Board;
use c6_core::{EntityId, PlotId};
use c6_rules::{CityState, CompiledRules, Feature, Leader, Terrain, starts::Start};
use region::{Region, Regions};

/// Script GetPlotXY walks rectangular axial deltas, with DX outermost.
/// In particular a scan from -2 to +2 reaches two opposite corners four
/// hexes away. Only GetPlotXYWithRangeCheck clips those corners.
fn offsets(b: &Board, p: PlotId, r: i32, last: i32) -> impl Iterator<Item = (PlotId, i32)> + '_ {
    let g = b.geometry();
    let c = g.coord(p);
    let x = i32::from(c.x) - i32::from(c.y) / 2;
    (-r..=last).flat_map(move |dx| {
        (-r..=last).filter_map(move |dy| {
            let y = i32::from(c.y) + dy;
            let mut x = x + dx + y / 2;
            if g.wrap_x() {
                x = x.rem_euclid(g.width().into());
            }
            if y < 0 || x < 0 || x >= i32::from(g.width()) || y >= i32::from(g.height()) {
                return None;
            }
            let q = g.plot_at(x as u16, y as u16)?;
            Some((q, dx.abs().max(dy.abs()).max((dx + dy).abs())))
        })
    })
}
fn around(b: &Board, p: PlotId, r: i32, last: i32) -> impl Iterator<Item = PlotId> + '_ {
    offsets(b, p, r, last).map(|v| v.0)
}

fn ocean(b: &Board, p: PlotId) -> bool {
    b.terrain(p) == Terrain::Ocean && b.feature(p) == Feature::None && b.natural_wonder(p).is_none()
}

fn ocean_candidates(b: &Board, radius: usize) -> impl Iterator<Item = PlotId> + '_ {
    let mut run = 0;
    (0..b.plot_count()).filter_map(move |i| {
        if ocean(b, PlotId::from_index(i)) {
            run += 1;
            if run > 2 * radius {
                return Some(PlotId::from_index(i - radius));
            }
        } else {
            run = 0;
        }
        None
    })
}

fn set_ocean(
    b: &Board,
    candidates: &[PlotId],
    clearance: u16,
    seats: &[usize],
    starts: &mut [PlotId],
) {
    let mut taken: Vec<_> = starts
        .iter()
        .copied()
        .filter_map(PlotId::into_option)
        .collect();
    let g = b.geometry();
    let mut pool = Vec::new();
    for radius in (0..=clearance).rev() {
        pool.extend(
            candidates
                .iter()
                .copied()
                .filter(|&p| g.neighborhood(p, radius).all(|q| ocean(b, q))),
        );
        if pool.len() >= seats.len() {
            break;
        }
    }
    if pool.len() < seats.len() {
        return;
    }
    for &i in seats {
        let mut ranked: Vec<_> = pool
            .iter()
            .map(|&p| {
                (
                    p,
                    taken
                        .iter()
                        .map(|&q| g.distance(p, q))
                        .min()
                        .unwrap_or(u32::MAX),
                )
            })
            .collect();
        region::order(&mut ranked, |v| v.1);
        starts[i] = ranked[0].0;
        taken.push(starts[i]);
    }
}

fn scores(w: &WorldMut<'_>) -> Vec<u32> {
    let b = w.state().board();
    (0..b.plot_count())
        .map(PlotId::from_index)
        .map(|p| {
            if b.continent(p) == 0 {
                0
            } else {
                fertility::base(w.state(), p)
            }
        })
        .collect()
}

fn assign(
    w: &mut WorldMut<'_>,
    bases: &[Terrain],
    plots: &[PlotId],
    seats: &[Start],
    minor: bool,
) -> Vec<PlotId> {
    let mut rng = w.state().rng().map;
    let chosen = bias::assign(w.state().board(), bases, plots, seats, minor, &mut rng);
    w.set_map_rng(rng);
    chosen
}

pub(super) fn place(
    w: &mut WorldMut<'_>,
    stock: (MapSize, MapScript),
    majors: usize,
    leaders: &[Leader],
    roster: &[CityState],
    bases: &[Terrain],
    mode: StartPosition,
) -> Vec<PlotId> {
    let r = w.rules();
    let seats: Vec<_> = (0..majors)
        .map(|i| {
            r.leader(leaders.get(i).copied())
                .map(|d| d.start.clone())
                .unwrap_or_default()
        })
        .collect();
    let water: Vec<_> = (0..majors).filter(|&i| seats[i].ocean).collect();
    let water_map = matches!(
        stock.1,
        MapScript::SmallContinents | MapScript::IslandPlates
    );
    let (range, per_seat) = if water_map { (2, 1) } else { (3, 8) };
    let all =
        !water.is_empty() && ocean_candidates(w.board(), range).count() < per_seat * water.len();
    let land: Vec<_> = (0..majors).filter(|&i| all || !seats[i].ocean).collect();
    let mut values = scores(w);
    let minimum = match stock.1 {
        MapScript::Continents => (150, 50),
        MapScript::Pangaea => (300, 50),
        MapScript::Fractal | MapScript::SplinteredFractal => (175, 50),
        MapScript::SmallContinents => (110, 25),
        MapScript::IslandPlates => (85, 5),
    };
    let mut regions = Regions::new(w.state().board(), &values, minimum, land.len());
    let default = usize::from(MapSettings::stock(stock.0).major_players);
    let luxury = (5 * default).div_ceil(4) + default * 3 / 2 > land.len() + roster.len();
    let mut plots = Vec::new();
    for region in regions.major.iter().take(land.len()).rev() {
        if let Some(p) = placement::choose(
            w,
            region,
            &regions.area,
            &values,
            &plots,
            None,
            luxury,
            mode,
            water_map,
        ) {
            if p.accepted {
                placement::boost(w, p.plot);
                // Resources can change fertility in a neighboring region.
                for n in neighbors(w.state().board(), p.plot) {
                    values[n.index()] = fertility::base(w.state(), n);
                }
                values[p.plot.index()] = fertility::base(w.state(), p.plot);
            }
            plots.push(p.plot);
        }
    }
    let active: Vec<_> = land.iter().map(|&i| seats[i].clone()).collect();
    let mut assigned = assign(w, bases, &plots, &active, false);
    let mut starts = vec![PlotId::NONE; majors];
    for (&i, &p) in land.iter().zip(&assigned) {
        starts[i] = p;
    }
    balance::apply(w, &plots, mode);
    if !roster.is_empty() {
        if mode != StartPosition::Standard {
            values = scores(w);
        }
        // StartPosMap is ordered by plot ID, regardless of player order.
        assigned.retain(|p| *p != PlotId::NONE);
        assigned.sort_unstable();
        regions.minors(w.state(), &values, &assigned, roster.len());
        let mut minor = Vec::new();
        for region in &regions.minor {
            if minor.len() == roster.len() {
                break;
            }
            if let Some(p) = placement::choose(
                w,
                region,
                &regions.area,
                &values,
                &plots,
                Some(&minor),
                false,
                mode,
                water_map,
            ) {
                minor.push(p.plot);
            }
        }
        let seats: Vec<_> = roster.iter().copied().map(Start::minor).collect();
        starts.extend(assign(w, bases, &minor, &seats, true));
    }
    if !water.is_empty() {
        let clearance = if water_map { 1 } else { 3 };
        let candidates: Vec<_> = ocean_candidates(w.board(), clearance).collect();
        set_ocean(
            w.board(),
            &candidates,
            clearance as u16,
            &water,
            &mut starts[..majors],
        );
    }
    starts
}

pub(super) fn villages(w: &mut WorldMut<'_>, starts: &[PlotId]) {
    let g = w.state().board().geometry().clone();
    let mut placed = 0;
    for x in 0..g.width() {
        for y in 0..g.height() {
            let visited = usize::from(x) * usize::from(g.height()) + usize::from(y);
            if placed != 0 && visited <= placed * 128 {
                continue;
            }
            let p = g.plot_at(x, y).unwrap();
            let b = w.state().board();
            if !b.is_passable_land(p)
                || b.natural_wonder(p).is_some()
                || b.resource(p).is_some()
                || !matches!(
                    b.feature(p),
                    Feature::None
                        | Feature::Rainforest
                        | Feature::Woods
                        | Feature::Marsh
                        | Feature::Floodplains
                )
            {
                continue;
            }
            if offsets(b, p, 3, 2).any(|(q, d)| d <= 3 && b.has_goody(q))
                || offsets(b, p, 3, 3).any(|(q, d)| d <= 4 && starts.contains(&q))
            {
                continue;
            }
            if w.draw_map(2) == 1 {
                w.place_village(p);
                placed += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
