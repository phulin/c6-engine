use crate::PlayerView;
use c6_core::BitSet;
use c6_sim::state::PlayerKind;

impl PlayerView<'_> {
    /// The XP2 minor strategy's single aggregate verdict. Only areas
    /// containing our own cities and over half explored can contribute.
    /// Neither the underlying shape nor any hidden plot is exposed.
    pub fn settled_island_status(&self) -> Option<bool> {
        if !matches!(
            self.player.kind,
            PlayerKind::CityState | PlayerKind::FreeCities
        ) || self.player.cities.is_empty()
        {
            return None;
        }
        let b = self.world.state().board();
        let mut seen = BitSet::new(b.plot_count());
        let mut pending = Vec::new();
        // An area twice as large as all explored plots cannot qualify.
        // This avoids a continent-wide flood every early activation.
        let limit = 2 * self.player.discovered.count_ones() as usize;
        if limit == 0 {
            return None;
        }
        let mut status = None;
        for (_, c) in self.owned_cities() {
            if !seen.insert(c.plot.index()) {
                continue;
            }
            pending.clear();
            pending.push(c.plot);
            let mut cursor = 0;
            let mut revealed = 0usize;
            while cursor < pending.len() && pending.len() < limit {
                let p = pending[cursor];
                cursor += 1;
                revealed += usize::from(self.is_discovered(p));
                for n in b.geometry().neighbors_raw(p) {
                    if n.is_some() && b.is_passable_land(n) && seen.insert(n.index()) {
                        pending.push(n)
                    }
                }
            }
            let size = pending.len();
            if size >= limit {
                // An unfinished search must not split the next city's area.
                for &p in &pending {
                    seen.remove(p.index());
                }
            } else if 2 * revealed > size {
                let coast = pending.iter().filter(|&&p| b.is_coastal_land(p)).count();
                if coast < size * 20 / 100 {
                    return Some(false);
                }
                status = Some(true)
            }
        }
        status
    }
}

impl PlayerView<'_> {
    /// Whether a discovered location belongs to a settlement region.
    /// Water and impassable terrain have none. Small islands qualify.
    pub fn has_observed_region(&self, plot: c6_core::PlotId) -> bool {
        plot.index() < self.plot_count()
            && self.is_discovered(plot)
            && self
                .world
                .state()
                .board()
                .camp_regions()
                .get(plot.index())
                .is_some_and(|&id| id != 0)
    }
}

/// Only the adjustment applicable to a currently available promotion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReconPriority {
    Terrain,
    Sight,
    Neutral,
}

impl PlayerView<'_> {
    /// The minor's promotion evaluator consumes one fixed verdict. No map
    /// dimensions, locations or user-selected thresholds enter the query.
    pub fn recon_promotion_priority(&self, id: c6_core::UnitId) -> Option<ReconPriority> {
        use c6_rules::{ModifierOp, RuleFlag, UnitClass};
        let u = self.own_unit(id)?;
        if !matches!(
            self.player.kind,
            PlayerKind::CityState | PlayerKind::FreeCities
        ) || self.rules().unit(u.kind).promotion_class != UnitClass::Recon
        {
            return None;
        }
        let mut terrain = false;
        let mut sight = false;
        for m in self
            .iter_tactical_promotions(id)
            .flat_map(|k| &self.rules().promotion(k).modifiers)
        {
            match m.op {
                ModifierOp::SetFlag(RuleFlag::IgnoreHills | RuleFlag::IgnoreWoods) => {
                    terrain = true
                }
                ModifierOp::SetFlag(RuleFlag::SeeThroughFeatures) => sight = true,
                _ => {}
            }
        }
        if !terrain && !sight {
            return None;
        }
        let fraction = self.recon_area_revealed(u.plot)?;
        Some(if terrain && fraction <= 0.25 {
            ReconPriority::Terrain
        } else if sight && fraction > 0.75 {
            ReconPriority::Sight
        } else {
            ReconPriority::Neutral
        })
    }

    fn recon_area_revealed(&self, location: c6_core::PlotId) -> Option<f32> {
        use c6_core::{EntityId, PlotId};
        let b = self.world.state().board();
        let regions = b.camp_regions();
        let mut seen = BitSet::new(b.plot_count());
        let mut component = Vec::new();
        let mut ordinal = 0;
        // Map/Area/Builder numbers connected components by their first plot.
        // Impassable land and water also consume ordinals.
        let category = |p| {
            (
                b.terrain(p).is_water(),
                b.is_passable_land(p) || b.is_navigable_water(p),
            )
        };
        for index in 0..b.plot_count() {
            if !seen.insert(index) {
                continue;
            }
            ordinal += 1;
            let start = PlotId::from_index(index);
            let kind = category(start);
            component.clear();
            component.push(start);
            let mut cursor = 0;
            while cursor < component.len() {
                let p = component[cursor];
                cursor += 1;
                for n in b.geometry().neighbors_raw(p) {
                    if n.is_some() && category(n) == kind && seen.insert(n.index()) {
                        component.push(n);
                    }
                }
            }
            if seen.contains(location.index()) {
                let visible = component.iter().filter(|&&p| self.is_visible(p)).count();
                // Targets.cpp credits revealed-only cells by region ID in
                // the area table. Both ID sequences restart on map rebuild.
                let remembered = regions
                    .iter()
                    .enumerate()
                    .filter(|&(i, &r)| {
                        usize::from(r) == ordinal
                            && self.player.discovered.contains(i)
                            && !self.player.visible.contains(i)
                    })
                    .count();
                return Some((visible + remembered) as f32 / component.len() as f32);
            }
        }
        None
    }
}
