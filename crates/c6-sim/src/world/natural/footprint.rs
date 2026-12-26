//! XP2 native shapes plus the custom rotations in NaturalWonderGenerator.
use c6_core::{Direction, EntityId, PlotId};
use c6_rules::{
    Feature, Terrain,
    natural::{CoastRule, Footprint, Landmark, WonderTerrain},
};
use c6_state::Board;

pub(super) struct Sites<'a> {
    pub board: &'a Board,
    pub bases: &'a [Terrain],
    pub placed: &'a [PlotId],
    pub ice: &'a [PlotId],
}

impl Sites<'_> {
    fn terrain(&self, p: PlotId) -> u32 {
        let b = self.board;
        if b.terrain(p) == Terrain::Mountain {
            WonderTerrain::bit(self.bases[p.index()], false, true)
        } else {
            WonderTerrain::bit(b.terrain(p), b.is_hills(p), false)
        }
    }
    fn valid(&self, p: PlotId, s: &Landmark) -> bool {
        let b = self.board;
        let lake = b.feature(p) == Feature::Lake;
        if (b.feature(p) != Feature::None && !lake)
            || b.natural_wonder(p).is_some()
            || (s.no_river && b.has_any_river(p))
            || (if lake {
                !s.lake
            } else {
                self.terrain(p) & s.valid.0 == 0
            })
        {
            return false;
        }
        let g = b.geometry();
        let mut coast = false;
        let mut land = false;
        let mut feature = false;
        let mut matching = s.adjacent_terrain.0 == 0;
        for q in g
            .neighbors_raw(p)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if (s.no_river && b.has_any_river(q))
                || (s.clear_neighbors && !matches!(b.feature(q), Feature::None | Feature::Lake))
                || (s.lake && b.feature(q) == Feature::Lake)
                || self.terrain(q) & s.excluded.0 != 0
            {
                return false;
            }
            coast |= b.is_navigable_water(q) && b.feature(q) != Feature::Lake;
            land |= b.terrain(q).is_passable_land();
            matching |= self.terrain(q) & s.adjacent_terrain.0 != 0;
            feature |= Some(b.feature(q)) == s.adjacent_feature;
        }
        coast &= !b.terrain(p).is_water();
        if !matching
            || (s.adjacent_land && !land)
            || (s.adjacent_feature.is_some() && !feature)
            || matches!(
                (s.coast, coast),
                (CoastRule::Inland, true) | (CoastRule::Coastal, false)
            )
        {
            return false;
        }
        if let Some((low, high)) = s.land_distance {
            let nearest = g
                .in_radius(p, u32::from(high))
                .filter_map(|(q, d)| (!b.terrain(q).is_water()).then_some(d))
                .min();
            if nearest.is_none_or(|d| d < u32::from(low)) {
                return false;
            }
        }
        // AVOID_FEATURE_MAX_MULTIPLIER 0.004 is one Q8 step.
        if s.avoid_ice
            && self
                .ice
                .iter()
                .any(|&q| g.distance(p, q) <= (b.plot_count() as u32 / 256).min(24))
        {
            return false;
        }
        !self.placed.iter().any(|&q| g.distance(p, q) <= 8)
    }
    pub fn footprint(&self, p: PlotId, s: &Landmark) -> Option<[PlotId; 4]> {
        use Footprint::*;
        if !self.valid(p, s) {
            return None;
        }
        if s.shape == Single {
            return Some([p, PlotId::NONE, PlotId::NONE, PlotId::NONE]);
        }
        let b = self.board;
        let next = |q: PlotId, i: usize| b.geometry().neighbor(q, Direction::ALL[i % 6]);
        let good = |q: &PlotId| self.valid(*q, s);
        let water = |q: PlotId| b.terrain(q).is_water();
        let sea = |i| next(p, i).is_some_and(|q| water(q) && b.feature(q) != Feature::Lake);
        if s.shape == Causeway {
            if water(p) || b.is_hills(p) {
                return None;
            }
            let dir = [3, 2, 4, 1, 5, 0].into_iter().find(|&i| sea(i))?;
            return Some([p, next(p, dir)?, PlotId::NONE, PlotId::NONE]);
        }
        if s.shape == Dover {
            let dir = if sea(4) && next(p, 3).is_some_and(water) {
                2
            } else if sea(3) && sea(2) {
                1
            } else if next(p, 3).is_some() && sea(2) && sea(1) {
                0
            } else {
                return None;
            };
            return Some([p, next(p, dir).filter(good)?, PlotId::NONE, PlotId::NONE]);
        }
        if s.shape == Fjord && (0..6).any(|i| next(p, i).is_none_or(water)) {
            return None;
        }
        let dirs: &[usize] = match s.shape {
            EastPair => &[1],
            Paititi => &[2],
            Fjord => &[2, 1, 3, 4, 0, 5],
            _ => &[0, 1, 2, 3, 4, 5],
        };
        for &i in dirs {
            let Some(a) = next(p, i).filter(good) else {
                continue;
            };
            if matches!(s.shape, Pair | EastPair) {
                return Some([p, a, PlotId::NONE, PlotId::NONE]);
            }
            let second = if matches!(s.shape, Line | Elbow) {
                next(a, i)
            } else {
                next(p, i + 1)
            };
            let Some(c) = second.filter(good) else {
                continue;
            };
            // Piopiotahi tests the seaward edge only on the first valid land pair.
            if s.shape == Fjord
                && ![next(a, i)?, next(c, i)?, next(c, i + 1)?]
                    .into_iter()
                    .all(water)
            {
                return None;
            }
            let last = match s.shape {
                Parallelogram => next(c, i),
                Elbow => next(p, i + 5),
                _ => return Some([p, a, c, PlotId::NONE]),
            };
            if let Some(d) = last.filter(good) {
                return Some([p, a, c, d]);
            }
        }
        None
    }
}
