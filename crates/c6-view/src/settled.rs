use crate::PlayerView;
use c6_core::BitSet;
use c6_sim::state::PlayerKind;

impl PlayerView<'_> {
    pub fn npc_naval_objective(&self) -> Option<(c6_core::PlotId, c6_core::PlotId, i32)> {
        if self.player.kind != PlayerKind::CityState {
            return None;
        }
        let s = self.sim.state();
        let b = s.board();
        let mut best = None;
        let mut size = 0;
        for (id, c) in self.cities_in_slot_order() {
            if c.population <= size
                || !self.coastal_city(id)
                    && !c.districts.iter().any(|&d| {
                        self.own_district(d).is_some_and(|d| {
                            d.completed
                                && self.rules().district(d.kind).role
                                    == c6_rules::DistrictRole::Harbor
                        })
                    })
            {
                continue;
            }
            if let Some((p, _)) = self
                .plots_within(c.plot, 4)
                .find(|&(p, _)| b.terrain(p).is_water() && b.feature(p) != c6_rules::Feature::Lake)
            {
                size = c.population;
                best = Some((c.plot, p));
            }
        }
        let (home, sea) = best?;
        let resistance = s
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
            .map(|(_, p)| i32::from(p.highest_melee_strength))
            .max()
            .unwrap_or(0);
        Some((home, sea, resistance))
    }

    /// ArmyKnowledge groups positions by live physical area, including peaks.
    pub fn npc_area(&self, start: c6_core::PlotId) -> BitSet {
        let b = self.sim.state().board();
        let mut area = BitSet::new(b.plot_count());
        if self.player.kind == PlayerKind::Major || start.index() >= b.plot_count() {
            return area;
        }
        let water = b.terrain(start).is_water();
        let impassable = b.is_impassable(start);
        let mut pending = vec![start];
        area.insert(start.index());
        while let Some(p) = pending.pop() {
            for n in b.geometry().neighbors_raw(p) {
                if n.is_some()
                    && b.terrain(n).is_water() == water
                    && b.is_impassable(n) == impassable
                    && area.insert(n.index())
                {
                    pending.push(n);
                }
            }
        }
        area
    }

    pub fn npc_region(&self, plot: c6_core::PlotId) -> u16 {
        if self.player.kind == PlayerKind::Major {
            return 0;
        }
        self.sim
            .state()
            .board()
            .camp_regions()
            .get(plot.index())
            .copied()
            .unwrap_or_default()
    }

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
        let mut status = None;
        for (_, city) in self.owned_cities() {
            let (revealed, island) = self.observed_area(city.plot)?;
            if revealed > 0.5 {
                if !island {
                    return Some(false);
                }
                status = Some(true);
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
                .sim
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
        let (fraction, _) = self.observed_area(u.plot)?;
        Some(if terrain && fraction <= 0.25 {
            ReconPriority::Terrain
        } else if sight && fraction > 0.75 {
            ReconPriority::Sight
        } else {
            ReconPriority::Neutral
        })
    }

    fn observed_area(&self, location: c6_core::PlotId) -> Option<(f32, bool)> {
        use c6_core::{EntityId, PlotId};
        let b = self.sim.state().board();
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
                let coast = component.iter().filter(|&&p| b.is_coastal_land(p)).count();
                let fraction = (visible + remembered) as f32 / component.len() as f32;
                return Some((fraction, coast >= component.len() * 20 / 100));
            }
        }
        None
    }
}
