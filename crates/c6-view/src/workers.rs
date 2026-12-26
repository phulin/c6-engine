//! Owned-site queries for planning construction before a builder arrives.
use super::*;
use c6_rules::{Channel, TargetKind};
use c6_sim::modifiers::{self, EvalContext};

impl PlayerView<'_> {
    pub fn worker_plots(&self, city: CityId) -> Vec<PlotId> {
        let Some(c) = self
            .state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
        else {
            return vec![];
        };
        self.state
            .board()
            .geometry()
            .city_plots(c.plot)
            .filter(|&p| self.visible_owning_city(p) == Some(city) && p != c.plot)
            .collect()
    }

    fn visible_site(&self, p: PlotId) -> bool {
        p.index() < self.plot_count()
            && self.is_visible(p)
            && self.state.board().owner(p) == Some(self.actor)
    }

    /// Future builder actions use the same territory and placement checks as execution.
    /// Do not project a harvest, feature clearing or replacement onto a resource.
    pub fn worker_improvements_at(&self, p: PlotId) -> Vec<ImprovementKind> {
        if !self.visible_site(p) {
            return vec![];
        }
        let b = self.state.board();
        let resource = b.resource(p).filter(|&k| {
            self.state
                .sees_resource(self.player, self.rules.resource(k))
        });
        let ids = self.stock_ids;
        self.rules
            .improvements
            .iter()
            .filter(|d| {
                if d.engineer_only
                    || d.adjacent_build
                    || d.exclusive_builder.is_some_and(|u| u != ids.builder)
                {
                    return false;
                }
                if let Some(k) = resource {
                    if self.rules.resource(k).improvement_on(b.terrain(p)) != d.kind {
                        return false;
                    }
                } else {
                    use c6_rules::{Feature::*, Terrain};
                    if d.kind == ids.farm
                        && !matches!(b.feature(p), VolcanicSoil | Floodplains)
                        && (b.feature(p) != None
                            || !matches!(b.terrain(p), Terrain::Grassland | Terrain::Plains)
                            || b.is_hills(p) && !self.player.has_civic(ids.c_civil_engineering))
                    {
                        return false;
                    }
                    if d.mine && !matches!(b.feature(p), None | VolcanicSoil) {
                        return false;
                    }
                    if d.lumber_mill
                        && !(b.feature(p) == Woods
                            || b.feature(p) == Rainforest
                                && self.player.has_civic(ids.c_mercantilism))
                    {
                        return false;
                    }
                }
                economy::improvement_site(self.rules, self.state, self.actor, p, d.kind).is_ok()
            })
            .map(|d| d.kind)
            .collect()
    }

    pub fn repairable_improvement(&self, p: PlotId) -> Option<ImprovementKind> {
        if !self.visible_site(p) {
            return None;
        }
        let b = self.state.board();
        let k = b.improvement(p)?;
        (b.is_improvement_pillaged(p)
            && !b.is_flooded(p)
            && !(self.rules.improvement(k).drought_vulnerable
                && self.state.climate().disasters.drought_at(p)))
        .then_some(k)
    }

    pub fn improvement_base_yields(&self, p: PlotId, k: ImprovementKind) -> Option<Yields> {
        if !self.visible_site(p) {
            return None;
        }
        let d = self.rules.improvements.get(k.index())?;
        Some(d.yields + economy::improvement_adjacency(self.rules, self.state, p, d))
    }

    pub fn builder_charge_cost(&self) -> i32 {
        let extra = modifiers::sum_i32(
            self.rules,
            self.state,
            TargetKind::Player,
            Channel::BuilderCharges,
            &EvalContext::for_player(self.actor),
        );
        economy::production_cost_hundredths(
            self.rules,
            self.state,
            self.actor,
            ProductionItem::Unit(self.stock_ids.builder),
        ) / 100
            / (3 + extra).max(1)
    }

    pub fn city_housing(&self, city: CityId) -> Option<i32> {
        self.player
            .cities
            .contains(&city)
            .then(|| economy::city_housing(self.rules, self.state, city))
    }

    pub fn city_net_amenities(&self, city: CityId) -> Option<i32> {
        self.player
            .cities
            .contains(&city)
            .then(|| economy::city_net_amenities(self.rules, self.state, city))
    }
}
