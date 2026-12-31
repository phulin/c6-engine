//! Deterministic hydrology, terrain features and start scoring. Only the
//! map random stream is consumed, before any players are activated.
use crate::WorldMut;
use crate::state::Board;
use c6_core::{Direction, EntityId, PlotId};
use c6_rules::{Feature, Terrain};

pub(super) fn neighbors(b: &Board, p: PlotId) -> impl Iterator<Item = PlotId> {
    b.geometry()
        .neighbors_raw(p)
        .into_iter()
        .filter_map(PlotId::into_option)
}

/// Before vegetation, land and water areas separate impassable peaks
/// from traversable terrain. Landmasses of water up to nine tiles are lakes.
pub(super) fn areas(b: &Board) -> Vec<Vec<usize>> {
    let mut seen = vec![false; b.plot_count()];
    let mut result = Vec::new();
    for start in 0..seen.len() {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let t = b.terrain(PlotId::from_index(start));
        let mountains = t == Terrain::Mountain;
        let mut plots = vec![start];
        let mut next = 0;
        while next < plots.len() {
            for q in neighbors(b, PlotId::from_index(plots[next])) {
                let terrain = b.terrain(q);
                if !seen[q.index()]
                    && terrain.is_water() == t.is_water()
                    && (terrain == Terrain::Mountain) == mountains
                {
                    seen[q.index()] = true;
                    plots.push(q.index());
                }
            }
            next += 1;
        }
        result.push(plots);
    }
    result
}

pub(super) fn custom_water(world: &mut WorldMut<'_>) {
    let b = world.state().board();
    let plot_count = b.plot_count();
    let width = b.geometry().width();
    let height = b.geometry().height();
    lakes(world);

    // Trace short river segments from distinct land sources.
    let mut sources: Vec<_> = (0..plot_count)
        .map(PlotId::from_index)
        .filter(|&p| world.state().board().is_passable_land(p))
        .collect();
    world.shuffle_map(&mut sources);
    let river_count = ((width as usize * height as usize) / 220).clamp(3, 18);
    let mut river_edges = Vec::with_capacity(river_count * 16);
    for (river, mut cur) in sources.into_iter().take(river_count).enumerate() {
        for _ in 0..8 {
            let dir = Direction::ALL[world.draw_map(6) as usize];
            if let Some(next) = world.state().board().geometry().neighbor(cur, dir) {
                if world.state().board().terrain(next).is_water() {
                    break;
                }
                let new_edge = !world.state().board().has_river_edge(cur, dir);
                world.set_river(cur, dir);
                if new_edge {
                    river_edges.push((cur, river as u32, dir.bit()));
                    river_edges.push((next, river as u32, dir.opposite().bit()));
                }
                cur = next;
            }
        }
    }
    floodplains(world, &river_edges);
}

fn lakes(world: &mut WorldMut<'_>) {
    let n = world.state().board().plot_count();
    let mut inland: Vec<_> = (0..n)
        .map(PlotId::from_index)
        .filter(|&p| {
            let b = world.state().board();
            b.is_passable_land(p)
                && !b.is_hills(p)
                && neighbors(b, p).count() == 6
                && neighbors(b, p).all(|q| !b.terrain(q).is_water())
        })
        .collect();
    world.shuffle_map(&mut inland);
    let mut chosen = Vec::new();
    for p in inland {
        if chosen.len() >= n / 550 {
            break;
        }
        if chosen
            .iter()
            .any(|&q| world.state().board().geometry().distance(p, q) < 6)
        {
            continue;
        }
        world.set_terrain(p, Terrain::Coast, false);
        world.set_feature(p, Feature::None);
        chosen.push(p);
    }
    // Include small basins already present in the elevation field.
    for basin in areas(world.state().board()) {
        if basin.len() <= 9
            && world
                .state()
                .board()
                .terrain(PlotId::from_index(basin[0]))
                .is_water()
        {
            for i in basin {
                let q = PlotId::from_index(i);
                world.set_terrain(q, Terrain::Coast, false);
                world.set_feature(q, Feature::Lake);
            }
        }
    }
}

/// Pangaea and Continents trace inland to coast. XP2 scans distinct bank
/// plots in reverse insertion order and keeps the first run of 4 to 10.
pub(super) fn floodplains(w: &mut WorldMut<'_>, edges: &[(PlotId, u32, u8)]) {
    for group in edges.chunk_by(|a, b| a.1 == b.1) {
        let river = group[0].1;
        let mut banks = Vec::new();
        for &(p, _, edge) in group {
            if let Some((_, mask)) = banks.iter_mut().find(|(plot, _)| *plot == p) {
                *mask |= edge;
            } else {
                banks.push((p, edge));
            }
        }
        banks.reverse();
        for &(p, _) in &banks {
            w.add_river_bank(p, river);
        }
        let b = w.state().board();
        let invalid = |&(p, _): &(PlotId, u8)| {
            b.is_hills(p)
                || !matches!(
                    b.terrain(p),
                    Terrain::Grassland | Terrain::Plains | Terrain::Desert
                )
                || !matches!(b.feature(p), Feature::None | Feature::Floodplains)
        };
        if let Some(run) = banks.split(invalid).find(|run| run.len() >= 4) {
            for &(p, mask) in run.iter().take(10) {
                w.set_feature(p, Feature::Floodplains);
                w.add_floodplain_edge(p, river, mask);
            }
        }
    }
}

pub fn features(
    world: &mut WorldMut<'_>,
    vegetation: Vec<(PlotId, Feature)>,
    bases: &[Terrain],
) -> Result<(), crate::TeamMatchError> {
    super::coast::ice(world);
    for (p, feature) in vegetation {
        let b = world.state().board();
        if b.is_passable_land(p) && b.feature(p) == Feature::None {
            world.set_feature(p, feature);
        }
    }
    super::natural::place(world, bases)?;
    volcanoes(world);
    Ok(())
}
fn volcanoes(world: &mut WorldMut<'_>) {
    let n = world.state().board().plot_count();
    let mut mountains: Vec<_> = (0..n)
        .map(PlotId::from_index)
        .filter(|&p| world.state().board().terrain(p) == Terrain::Mountain)
        .collect();
    world.shuffle_map_table(&mut mountains);
    let mut volcanoes = 0;
    for p in mountains {
        if volcanoes >= n / 450 {
            break;
        }
        if world.state().board().natural_wonder(p).is_some() {
            continue;
        }
        world.set_feature(p, Feature::Volcano);
        volcanoes += 1;
    }
}

fn bias_bonus(b: &Board, plot: PlotId, bias: c6_rules::StartBias) -> i32 {
    use c6_rules::StartBias::*;
    match bias {
        None => 0,
        River => 15 * i32::from(b.has_any_river(plot)),
        Coast => 15 * i32::from(b.is_coastal_land(plot)),
        _ => {
            neighbors(b, plot)
                .filter(|&p| match bias {
                    Jungle => b.feature(p) == Feature::Rainforest,
                    Hills => b.is_hills(p),
                    Desert => b.terrain(p) == Terrain::Desert,
                    Tundra => b.terrain(p) == Terrain::Tundra,
                    Plains => b.terrain(p) == Terrain::Plains,
                    Mountains => b.terrain(p) == Terrain::Mountain,
                    _ => false,
                })
                .count() as i32
                * 5
        }
    }
}

fn fertility(b: &Board, plot: PlotId) -> i32 {
    let mut score = if b.has_fresh_water(plot) {
        10
    } else if b.is_coastal_land(plot) {
        5
    } else {
        0
    };
    let mut food = 0;
    let mut production = 0;
    for p in neighbors(b, plot) {
        if b.is_passable_land(p) {
            score += 1;
            let y = b.terrain(p).base_yields() + b.feature(p).yields_on(b.terrain(p));
            food += y.food / 100;
            production += y.production / 100 + i32::from(b.is_hills(p));
        }
        score += 2 * i32::from(b.resource(p).is_some());
        if b.feature(p) == Feature::Volcano {
            score -= 5;
        }
    }
    score + food.min(10) + production.min(6)
}

/// Keep the shuffled order for ties and distribute majors across continents.
/// Relax spacing only when higher-priority placements exhaust candidates.
pub fn starts(
    b: &Board,
    candidates: &[PlotId],
    majors: usize,
    total: usize,
    continents: u8,
    biases: &[c6_rules::StartBias],
) -> Vec<PlotId> {
    let mut ranked = candidates.to_vec();
    ranked.sort_by_cached_key(|&p| std::cmp::Reverse(fertility(b, p)));
    let mut starts = Vec::with_capacity(total);
    let g = b.geometry();
    let sep = (u32::from(g.width().min(g.height())) / 3).clamp(5, 14);
    for i in 0..total {
        let bias = biases.get(i).copied().unwrap_or(c6_rules::StartBias::None);
        if bias != c6_rules::StartBias::None
            || (i > 0
                && biases
                    .get(i - 1)
                    .is_some_and(|b| *b != c6_rules::StartBias::None))
        {
            ranked.copy_from_slice(candidates);
            ranked.sort_by_cached_key(|&p| {
                std::cmp::Reverse(fertility(b, p) + bias_bonus(b, p, bias))
            });
        }
        let desired = 1 + (i % usize::from(continents)) as u8;
        let spacing = if i < majors { sep } else { 5 };
        let mut selected = None;
        for min in (4..=spacing).rev() {
            let eligible = |p: PlotId| starts.iter().all(|&s| g.distance(p, s) >= min);
            selected = ranked
                .iter()
                .copied()
                .find(|&p| b.continent(p) == desired && eligible(p))
                .or_else(|| ranked.iter().copied().find(|&p| eligible(p)));
            if selected.is_some() {
                break;
            }
        }
        if let Some(p) = selected {
            starts.push(p)
        } else {
            break;
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GameState;
    use c6_core::Direction;

    #[test]
    fn mouth_first_run_skips_short_stretches_and_caps_at_ten_banks() {
        let mut state = GameState::new(
            Board::new(16, 2, false, Terrain::Plains),
            Default::default(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut world = state.world_mut(&mut context);
        let mut segments = Vec::new();
        for i in 0..15 {
            world.set_river(PlotId::new(i), Direction::East);
            segments.push((PlotId::new(i), 1, Direction::East.bit()));
            segments.push((PlotId::new(i + 1), 1, Direction::West.bit()));
        }
        world.set_terrain(PlotId::new(12), Terrain::Plains, true);
        floodplains(&mut world, &segments);
        let board = world.state().board();
        let plots: Vec<_> = board.floodplains().map(|f| f.plot.index()).collect();
        assert_eq!(plots, (2..12).collect::<Vec<_>>());
        assert_eq!(
            board.floodplain(PlotId::new(4)).unwrap().edges.count_ones(),
            2
        );
        let river = world.state().climate().disasters.river(1).unwrap();
        assert_eq!(river.banks[0], PlotId::new(15));
    }
}
