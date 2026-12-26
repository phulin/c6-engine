//! Expansion 2 FeatureGenerator and CoastalLowlands map passes.
use c6_core::{EntityId, PlotId};
use c6_rules::{Feature, Terrain};
use c6_state::{Board, WorldMut, climate::Lowland};

fn neighbors(b: &Board, p: PlotId) -> impl Iterator<Item = PlotId> {
    b.geometry()
        .neighbors_raw(p)
        .into_iter()
        .filter_map(PlotId::into_option)
}

fn eligible_ice(b: &Board, p: PlotId) -> bool {
    b.terrain(p).is_water() && b.feature(p) == Feature::None && b.natural_wonder(p).is_none()
}

fn near_land(b: &Board, p: PlotId) -> bool {
    neighbors(b, p).any(|n| !b.terrain(n).is_water())
}

pub(super) fn ice(w: &mut WorldMut<'_>) {
    let b = w.state().board();
    let width = b.geometry().width() as usize;
    let count = b.plot_count();
    let target = count as f64 * 15. / 100.;
    let edges: Vec<_> = (0..width)
        .chain(count - width..count)
        .map(PlotId::from_index)
        .filter(|&p| eligible_ice(b, p) && !near_land(b, p))
        .collect();
    if edges.is_empty() {
        return;
    }
    let permanent = target * 15. / 100.;
    let threshold = 100. * permanent / edges.len() as f64;
    for p in edges {
        if eligible_ice(w.state().board(), p) && w.map_rng().below(100) as f64 <= threshold {
            w.set_feature(p, Feature::Ice);
        }
    }
    // Work inwards from the permanent polar cap. Freeze the candidate
    // list and neighbor counts before rolling each wave.
    let mut schedule = Vec::new();
    let mut candidates = Vec::new();
    for (i, percent) in [10, 10, 10, 10, 15, 15, 15].into_iter().enumerate().rev() {
        let b = w.state().board();
        candidates.clear();
        for p in (0..count)
            .map(PlotId::from_index)
            .filter(|&p| eligible_ice(b, p))
        {
            let adjacent = neighbors(b, p)
                .filter(|&n| b.feature(n) == Feature::Ice)
                .count();
            if adjacent > 0 {
                candidates.push((p, adjacent, near_land(b, p)));
            }
        }
        if candidates.is_empty() {
            break;
        }
        let needed = target * f64::from(percent) / 100.;
        let threshold = 100. * needed / candidates.len() as f64;
        for &(p, n, coastal) in &candidates {
            let chance = (threshold + 10. * n as f64) / if coastal { 5. } else { 1. };
            if w.map_rng().below(100) as f64 <= chance {
                w.set_feature(p, Feature::Ice);
                schedule.push((p, i as u8 + 1));
            }
        }
    }
    w.edit_climate(|c| c.melting_ice = schedule);
}

fn score(b: &Board, p: PlotId) -> Option<i32> {
    if !b.is_coastal_land(p)
        || b.is_hills(p)
        || b.terrain(p) == Terrain::Mountain
        || b.natural_wonder(p).is_some()
        || b.feature(p) == Feature::Floodplains
        || neighbors(b, p).any(|n| matches!(b.feature(n), Feature::Volcano | Feature::Lake))
    {
        return None;
    }
    if b.feature(p) == Feature::Marsh {
        return Some(1000);
    }
    let mut value = if b.has_any_river(p) { 700 } else { 500 };
    for n in neighbors(b, p) {
        if matches!(b.feature(n), Feature::Marsh | Feature::Floodplains) {
            value += 50;
        }
        if b.is_hills(n) || b.terrain(n) == Terrain::Mountain {
            value -= 50;
        }
        if b.terrain(n).is_water() {
            if b.natural_wonder(n).is_some() {
                return None;
            }
            value += 50;
        }
    }
    Some(value)
}

// Equal scores straddle the cutoff and elevation boundaries. Preserve
// the median-of-three partition order of Lua's table.sort.
pub(super) fn rank<T>(tiles: &mut [(T, i32)]) {
    if tiles.len() < 2 {
        return;
    }
    let end = tiles.len() - 1;
    if tiles[0].1 < tiles[end].1 {
        tiles.swap(0, end);
    }
    if end == 1 {
        return;
    }
    let mid = end / 2;
    if tiles[mid].1 > tiles[0].1 {
        tiles.swap(mid, 0);
    } else if tiles[mid].1 < tiles[end].1 {
        tiles.swap(mid, end);
    }
    if end == 2 {
        return;
    }
    tiles.swap(mid, end - 1);
    let pivot = tiles[end - 1].1;
    let (mut left, mut right) = (0, end - 1);
    loop {
        left += 1;
        while tiles[left].1 > pivot {
            left += 1;
        }
        right -= 1;
        while tiles[right].1 < pivot {
            right -= 1;
        }
        if left >= right {
            break;
        }
        tiles.swap(left, right);
    }
    tiles.swap(left, end - 1);
    rank(&mut tiles[..left]);
    rank(&mut tiles[left + 1..]);
}

pub(super) fn mark_lowlands(w: &mut WorldMut<'_>) {
    let b = w.state().board();
    let mut tiles: Vec<_> = (0..b.plot_count())
        .map(PlotId::from_index)
        .filter_map(|p| Some((p, score(b, p)?)))
        .collect();
    let total = tiles.len() * 45 / 100;
    rank(&mut tiles);
    for (i, &(p, _)) in tiles[..total].iter().enumerate() {
        let zone = if i < total / 3 {
            Lowland::OneMeter
        } else if i < 2 * total / 3 {
            Lowland::TwoMeters
        } else {
            Lowland::ThreeMeters
        };
        w.set_lowland(p, zone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapProfile, MatchConfig, world::generate_game};
    use c6_state::{DeltaLog, GameState};
    #[test]
    fn coastal_eligibility_prioritizes_marsh_and_excludes_hazards() {
        let mut state = GameState::new(1, 1, 500, Board::new(5, 5, false, Terrain::Grassland), 0);
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let p = PlotId::new(12);
        w.set_terrain(PlotId::new(13), Terrain::Coast, false);
        assert_eq!(score(w.state().board(), p), Some(550));
        w.set_river(p, c6_core::Direction::West);
        assert_eq!(score(w.state().board(), p), Some(750));
        w.set_feature(p, Feature::Marsh);
        assert_eq!(score(w.state().board(), p), Some(1000));
        for feature in [Feature::Lake, Feature::Volcano] {
            w.set_feature(PlotId::new(11), feature);
            assert_eq!(score(w.state().board(), p), None);
        }
        w.set_feature(PlotId::new(11), Feature::None);
        w.set_feature(p, Feature::Floodplains);
        assert_eq!(score(w.state().board(), p), None);
        w.set_feature(p, Feature::None);
        w.set_terrain(p, Terrain::Grassland, true);
        assert_eq!(score(w.state().board(), p), None);
    }
    #[test]
    fn coastal_generation_is_deterministic_and_groups_the_highest_scoring_45_percent() {
        let (r, ids) = c6_rules::stock_rules();
        for profile in [MapProfile::DuelPangaea, MapProfile::StandardContinents] {
            let cfg = MatchConfig {
                profile,
                ..Default::default()
            };
            let state = generate_game(r, ids, cfg);
            let second = generate_game(r, ids, cfg);
            assert_eq!(state.board(), second.board());
            assert_eq!(state.climate(), second.climate());
            assert!(!state.climate().melting_ice.is_empty());
            let sites = &state.climate().disasters;
            assert!(!sites.volcanoes.is_empty());
            assert!(sites.history.is_empty());
            for river in &sites.rivers {
                let count = river
                    .banks
                    .iter()
                    .filter(|&&p| {
                        state
                            .board()
                            .floodplain_rivers(p)
                            .iter()
                            .any(|f| f.river == river.id)
                    })
                    .count();
                assert!(count == 0 || (4..=10).contains(&count));
            }
            let b = state.board();
            let mut scores = Vec::new();
            let mut groups = [0usize; 3];
            for p in (0..b.plot_count()).map(PlotId::from_index) {
                assert_ne!(b.feature(p), Feature::VolcanicSoil);
                if let Some(value) = score(b, p) {
                    scores.push((b.lowland(p).map_or(3, |zone| zone as usize), value));
                } else {
                    assert!(b.lowland(p).is_none());
                }
                if let Some(zone) = b.lowland(p) {
                    groups[zone as usize] += 1;
                }
                if b.feature(p) == Feature::Ice {
                    assert!(b.resource(p).is_none());
                }
            }
            let n = scores.len() * 45 / 100;
            assert_eq!(groups, [n / 3, n * 2 / 3 - n / 3, n - n * 2 / 3]);
            scores.sort_by_key(|&(zone, score)| (zone, std::cmp::Reverse(score)));
            assert!(scores.windows(2).all(|pair| pair[0].1 >= pair[1].1));
        }
    }
}
