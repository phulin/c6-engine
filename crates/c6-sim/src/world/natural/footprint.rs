//! XP2 native shapes plus the custom rotations in NaturalWonderGenerator.
use crate::state::Board;
use c6_core::{Direction, EntityId, PlotId};
use c6_rules::{
    Feature, Terrain,
    natural::{CoastRule, Footprint, Landmark, WonderTerrain},
};

pub(super) struct Sites<'a> {
    pub board: &'a Board,
    pub bases: &'a [Terrain],
    pub placed: &'a [PlotId],
    pub ice: &'a [bool],
    pub cache: Option<&'a [Facts]>,
}

/// Facts shared by all wonder definitions before the first placement.
/// Re-read them from the board when validating the winning anchor.
#[derive(Clone, Copy, Default)]
pub(super) struct Facts {
    terrain: u32,
    adjacent: u32,
    features: u16,
    lake: bool,
    river: bool,
    coast: bool,
    passable: bool,
    land: bool,
}

impl Facts {
    fn terrain(b: &Board, bases: &[Terrain], p: PlotId) -> u32 {
        if b.terrain(p) == Terrain::Mountain {
            WonderTerrain::bit(bases[p.index()], false, true)
        } else {
            WonderTerrain::bit(b.terrain(p), b.is_hills(p), false)
        }
    }

    pub(super) fn read(b: &Board, bases: &[Terrain], p: PlotId, replace_feature: bool) -> Self {
        let lake = b.feature(p) == Feature::Lake;
        if (!replace_feature && !lake && b.feature(p) != Feature::None)
            || b.natural_wonder(p).is_some()
        {
            return Self::default();
        }
        let mut f = Self {
            terrain: Self::terrain(b, bases, p),
            lake,
            river: b.has_any_river(p),
            ..Self::default()
        };
        for q in b
            .geometry()
            .neighbors_raw(p)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            f.adjacent |= Self::terrain(b, bases, q);
            f.features |= 1 << b.feature(q) as u8;
            f.river |= b.has_any_river(q);
            f.coast |= b.is_navigable_water(q) && b.feature(q) != Feature::Lake;
            f.passable |= b.terrain(q).is_passable_land();
            f.land |= !b.terrain(q).is_water();
        }
        f.coast &= !b.terrain(p).is_water();
        f
    }

    #[inline]
    fn matches(self, s: &Landmark) -> bool {
        const LAKE: u16 = 1 << Feature::Lake as u8;
        const CLEAR: u16 = LAKE | (1 << Feature::None as u8);
        if self.lake {
            if !s.lake {
                return false;
            }
        } else if self.terrain & s.valid.0 == 0 {
            return false;
        }
        !(s.no_river && self.river
            || s.clear_neighbors && self.features & !CLEAR != 0
            || s.lake && self.features & LAKE != 0
            || self.adjacent & s.excluded.0 != 0
            || s.adjacent_terrain.0 != 0 && self.adjacent & s.adjacent_terrain.0 == 0
            || s.adjacent_land && !self.passable
            || s.adjacent_feature
                .is_some_and(|f| self.features & (1 << f as u8) == 0)
            || matches!(
                (s.coast, self.coast),
                (CoastRule::Inland, true) | (CoastRule::Coastal, false)
            ))
    }
}

/// AVOID_FEATURE_MAX_MULTIPLIER 0.004 is one Q8 step. Expand the ice
/// exclusion by hex rings on the wrapped geometry, visiting each cell once.
pub(super) fn ice_exclusion(b: &Board) -> Vec<bool> {
    let mut near = vec![false; b.plot_count()];
    let mut queue = Vec::with_capacity(near.len());
    for (i, flag) in near.iter_mut().enumerate() {
        let p = PlotId::from_index(i);
        if b.feature(p) == Feature::Ice {
            *flag = true;
            queue.push(p);
        }
    }
    let mut start = 0;
    for _ in 0..(b.plot_count() / 256).min(24) {
        let end = queue.len();
        if start == end {
            break;
        }
        for i in start..end {
            for q in b.geometry().neighbors_raw(queue[i]) {
                if q.is_some() && !near[q.index()] {
                    near[q.index()] = true;
                    queue.push(q);
                }
            }
        }
        start = end;
    }
    near
}

impl Sites<'_> {
    #[inline]
    fn valid(&self, p: PlotId, s: &Landmark, replace_feature: bool) -> bool {
        let f = self.cache.map_or_else(
            || Facts::read(self.board, self.bases, p, replace_feature),
            |facts| facts[p.index()],
        );
        if !f.matches(s) || (s.avoid_ice && self.ice[p.index()]) {
            return false;
        }
        let g = self.board.geometry();
        if let Some((low, high)) = s.land_distance {
            let nearest = if !self.board.terrain(p).is_water() {
                Some(0)
            } else if f.land && high > 0 {
                Some(1)
            } else if high <= 1 {
                None
            } else {
                g.in_radius(p, u32::from(high))
                    .filter_map(|(q, d)| (!self.board.terrain(q).is_water()).then_some(d))
                    .min()
            };
            if nearest.is_none_or(|d| d < u32::from(low)) {
                return false;
            }
        }
        !self.placed.iter().any(|&q| g.distance(p, q) <= 8)
    }
    pub fn footprint(
        &self,
        p: PlotId,
        s: &Landmark,
    ) -> Result<Option<[PlotId; 4]>, crate::TeamMatchError> {
        if !self.admits_anchor(p, s) {
            return Ok(None);
        }
        self.orientation(p, s, false)
    }

    pub(super) fn admits_anchor(&self, p: PlotId, s: &Landmark) -> bool {
        self.valid(p, s, false)
    }

    /// After strict admission the automatic setter rebuilds its shape
    /// with IgnoreExistingFeature. Custom rotations still need clear peers.
    pub(super) fn placement(
        &self,
        p: PlotId,
        s: &Landmark,
    ) -> Result<Option<[PlotId; 4]>, crate::TeamMatchError> {
        use Footprint::*;
        debug_assert!(self.cache.is_none());
        self.orientation(p, s, matches!(s.shape, Pair | Triangle | Parallelogram))
    }

    fn orientation(
        &self,
        p: PlotId,
        s: &Landmark,
        replace: bool,
    ) -> Result<Option<[PlotId; 4]>, crate::TeamMatchError> {
        use Footprint::*;
        if s.shape == Single {
            return Ok(Some([p, PlotId::NONE, PlotId::NONE, PlotId::NONE]));
        }
        let b = self.board;
        let next = |q: PlotId, i: usize| b.geometry().neighbor(q, Direction::ALL[i % 6]);
        let good = |q: &PlotId| self.valid(*q, s, replace);
        let water = |q: PlotId| b.terrain(q).is_water();
        let sea = |i| next(p, i).is_some_and(|q| water(q) && b.feature(q) != Feature::Lake);
        if s.shape == Causeway {
            if water(p) || b.is_hills(p) {
                return Ok(None);
            }
            let Some(dir) = [3, 2, 4, 1, 5, 0].into_iter().find(|&i| sea(i)) else {
                return Ok(None);
            };
            return Ok(Some([p, next(p, dir).unwrap(), PlotId::NONE, PlotId::NONE]));
        }
        if s.shape == Dover {
            let dir = if sea(4) && next(p, 3).is_some_and(water) {
                2
            } else if sea(3) && sea(2) {
                1
            } else if next(p, 3).is_some() && next(p, 1).is_some() && next(p, 2).is_none() {
                return Err(crate::TeamMatchError::WonderBoundary(p));
            } else if next(p, 3).is_some() && sea(2) && sea(1) {
                0
            } else {
                return Ok(None);
            };
            return Ok(next(p, dir)
                .filter(good)
                .map(|q| [p, q, PlotId::NONE, PlotId::NONE]));
        }
        if s.shape == Fjord && (0..6).any(|i| next(p, i).is_none_or(water)) {
            return Ok(None);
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
                return Ok(Some([p, a, PlotId::NONE, PlotId::NONE]));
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
            if s.shape == Fjord {
                let Some(first) = next(a, i) else {
                    return Ok(None);
                };
                if !water(first) {
                    return Ok(None);
                }
                // Only the southeast orientation indexes both peers unchecked.
                for peer in [next(c, i), next(c, i + 1)] {
                    if i == 2 && peer.is_none() {
                        return Err(crate::TeamMatchError::WonderBoundary(p));
                    }
                    if !peer.is_some_and(water) {
                        return Ok(None);
                    }
                }
            }
            let last = match s.shape {
                Parallelogram => next(c, i),
                Elbow => next(p, i + 5),
                _ => return Ok(Some([p, a, c, PlotId::NONE])),
            };
            if let Some(d) = last.filter(good) {
                return Ok(Some([p, a, c, d]));
            }
        }
        Ok(None)
    }
}
