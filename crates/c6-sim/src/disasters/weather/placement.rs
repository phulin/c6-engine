//! Weather origin scoring, spacing, footprints and prevailing winds.
use super::super::events::roll;
use c6_core::{BitSet, Direction, EntityId, PlayerId, PlotId};
use c6_rules::{
    CompiledRules, Feature,
    disasters::Source,
    weather::{Weather, winds},
};
use c6_state::{Board, GameState, PlayerKind, WorldMut};

/// XP2 tests ocean adjacency by the size of each connected water body.
/// Lakes and ice still count toward area, but ice cannot provide an entrance.
fn oceans(b: &Board) -> BitSet {
    let mut seen = BitSet::new(b.plot_count());
    let mut ocean = BitSet::new(b.plot_count());
    let mut area = Vec::new();
    for p in (0..b.plot_count()).map(PlotId::from_index) {
        if !b.terrain(p).is_water() || !seen.insert(p.index()) {
            continue;
        }
        area.clear();
        area.push(p);
        let mut i = 0;
        while i < area.len() {
            for n in b
                .geometry()
                .neighbors_raw(area[i])
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if b.terrain(n).is_water() && seen.insert(n.index()) {
                    area.push(n);
                }
            }
            i += 1;
        }
        if area.len() >= 10 {
            for &p in &area {
                if b.is_navigable_water(p) {
                    ocean.insert(p.index());
                }
            }
        }
    }
    ocean
}

pub(super) fn choose(w: &mut WorldMut<'_>, event: Weather) -> Option<PlotId> {
    let s = w.state();
    let b = s.board();
    let d = &s.climate().disasters;
    let g = b.geometry();
    let drought = event.source == Source::Drought;
    // ScoreStormPlot uses 0 required tiles for a one-hex event. The XP2
    // tile finder returns false for that request, so no ordinary start.
    if event.hexes <= 2 {
        return None;
    }
    let required = if drought {
        7
    } else if event.hexes > 18 {
        2
    } else {
        1
    };
    let mut valid = BitSet::new(b.plot_count());
    let ocean = drought.then(|| oceans(b));
    for p in (0..b.plot_count()).map(PlotId::from_index) {
        if !event.terrain(b.terrain(p)) {
            continue;
        }
        if let Some(ocean) = &ocean
            && (b.feature(p) != Feature::None
                || b.has_any_river(p)
                || g.neighbors_raw(p)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|n| ocean.contains(n.index())))
        {
            continue;
        }
        valid.insert(p.index());
    }
    if drought {
        for storm in &d.storms {
            for &p in &storm.affected {
                valid.remove(p.index());
            }
        }
    }
    let mut starts = Vec::new();
    for i in valid.iter_ones() {
        let p = PlotId::from_index(i);
        if required > 1 {
            let ring = g.neighbors_raw(p);
            if ring.contains(&PlotId::NONE)
                || ring.iter().filter(|q| valid.contains(q.index())).count() + 1 < required
            {
                continue;
            }
        }
        // Each valid center starts with score one. A spacing penalty of
        // even one removes it from the uniform (not weighted) site draw.
        let spaced = if drought {
            d.droughts
                .iter()
                .all(|prior| g.distance(p, prior.plots[6]) >= 15)
        } else {
            d.storms
                .iter()
                .all(|prior| g.distance(p, d.history[prior.history].current) >= 15)
        };
        if spaced {
            starts.push(p);
        }
    }
    (!starts.is_empty()).then(|| starts[roll(w, starts.len() as u32) as usize])
}

pub(super) fn wind(w: &mut WorldMut<'_>, p: PlotId, preview: bool) -> Option<Direction> {
    let g = w.state().board().geometry();
    let latitude = 180 * (i32::from(g.coord(p).y) * 100 / i32::from(g.height())) / 100 - 90;
    let neighbors = g.neighbors_raw(p);
    let possible =
        || winds(latitude).filter(|&(dir, _)| preview || neighbors[dir as usize] != PlotId::NONE);
    let total = possible().map(|(_, weight)| weight).sum();
    if total == 0 {
        return None;
    }
    let mut pick = roll(w, total);
    for (direction, weight) in possible() {
        if pick < weight {
            return Some(direction);
        }
        pick -= weight;
    }
    None
}

pub(super) fn footprint(b: &Board, center: PlotId, hexes: u8) -> Vec<PlotId> {
    let g = b.geometry();
    let mut plots = vec![center];
    let ring = g.neighbors_raw(center);
    match hexes {
        3 => plots.extend(
            [ring[0], ring[5]]
                .into_iter()
                .filter_map(PlotId::into_option),
        ),
        7 => plots.extend(ring.into_iter().filter_map(PlotId::into_option)),
        19 => plots.extend(super::super::damage::axial_radius_two(b, center)),
        _ => {}
    }
    plots
}

fn nearest(s: &GameState, p: PlotId) -> Option<PlayerId> {
    let alive = |id| {
        s.players()
            .get(id)
            .is_some_and(|o| o.alive && o.kind == PlayerKind::Major)
    };
    if let Some(host) = s.board().owner(p).filter(|&id| alive(id)) {
        return Some(host);
    }
    let g = s.board().geometry();
    s.players()
        .iter()
        .filter(|(id, _)| alive(*id))
        .flat_map(|(id, owner)| {
            owner
                .cities
                .iter()
                .filter_map(move |&k| s.cities().get(k).map(|c| (id, c.plot)))
        })
        .min_by_key(|&(_, q)| g.distance(p, q))
        .or_else(|| {
            s.players()
                .iter()
                .filter(|(id, _)| alive(*id))
                .filter_map(|(id, owner)| owner.start_plot.map(|q| (id, q)))
                .min_by_key(|&(_, q)| g.distance(p, q))
        })
        .map(|(id, _)| id)
}

/// NameManager selects uniformly among least-used citizen names. Store the
/// catalog index so display localization is independent of gameplay.
pub(super) fn name(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) -> Option<(PlayerId, u8)> {
    let s = w.state();
    let player = nearest(s, p)?;
    let count = r
        .leader(s.players().get(player)?.leader)
        .map_or(40, |l| l.citizen_names);
    let mut usage = vec![0u32; count as usize];
    for storm in &s.climate().disasters.storms {
        if let Some((id, i)) = storm.name
            && id == player
        {
            usage[i as usize] += 1;
        }
    }
    let min = *usage.iter().min()?;
    let indices = || usage.iter().enumerate().filter(|&(_, &v)| v == min);
    let selected = roll(w, indices().count() as u32);
    Some((player, indices().nth(selected as usize)?.0 as u8))
}
