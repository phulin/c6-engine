//! Owned-site queries for planning construction before a builder arrives.
use super::*;
use c6_core::{BitMask64, UnitKind};
use c6_sim::BuilderAction;
use c6_sim::modifiers::Evaluation;

impl PlayerView<'_> {
    pub fn worker_plots(&self, city: CityId) -> Vec<PlotId> {
        let Some(c) = self
            .sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
        else {
            return vec![];
        };
        self.sim
            .state()
            .board()
            .geometry()
            .city_plots(c.plot)
            .filter(|&p| self.visible_owning_city(p) == Some(city) && p != c.plot)
            .collect()
    }

    fn visible_site(&self, p: PlotId) -> bool {
        p.index() < self.plot_count()
            && self.is_visible(p)
            && self.sim.state().board().owner(p) == Some(self.actor)
    }

    /// Future builder actions use the same territory and placement checks as execution.
    /// Do not project a harvest, feature clearing or replacement onto a resource.
    pub fn worker_improvements_at(&self, p: PlotId) -> Vec<ImprovementKind> {
        self.worker_sites(p, None, false)
    }

    // Homeland's fallback tests placement only, in definition order.
    pub fn first_improvement_site(&self, plot: PlotId) -> Option<ImprovementKind> {
        if !self.visible_site(plot) {
            return None;
        }
        self.rules()
            .improvements
            .iter()
            .find(|d| {
                economy::projected_improvement_site(
                    self.sim.state(),
                    self.actor,
                    plot,
                    d.kind,
                    &[],
                    true,
                )
                .is_ok()
            })
            .map(|d| d.kind)
    }

    /// City plot forecasts include future unlocks and purchasable expansion sites.
    pub fn worker_prospects(
        &self,
        p: PlotId,
    ) -> (
        Vec<ImprovementKind>,
        Option<(BuilderAction, Vec<ImprovementKind>)>,
    ) {
        let direct = self.worker_sites(p, None, true);
        let clearing = self.clearings(p).first().copied().and_then(|a| {
            let choices = self.worker_sites(p, Some(a), true);
            (!choices.is_empty()).then_some((a, choices))
        });
        (direct, clearing)
    }
    pub fn homeland_resource(&self, p: PlotId) -> Option<c6_core::ResourceKind> {
        (self.player.kind == c6_sim::state::PlayerKind::CityState && self.visible_site(p))
            .then(|| self.sim.state().board().resource(p))
            .flatten()
    }
    pub fn worker_type(&self, k: ImprovementKind) -> Option<UnitKind> {
        let d = self.rules().improvement(k);
        let kind = d.exclusive_builder.unwrap_or(if d.engineer_only {
            UnitKind::MilitaryEngineer
        } else {
            UnitKind::Builder
        });
        (self.trainable_unit_type(kind) || self.owned_units().any(|(_, u)| u.kind == kind))
            .then_some(kind)
    }
    fn clearings(&self, p: PlotId) -> Vec<BuilderAction> {
        use BuilderAction::*;
        let s = self.sim.state();
        let b = s.board();
        let mut result = Vec::new();
        if (!self.visible_site(p) && !self.district_expansion_site(p))
            || s.fallout(p) > 0
            || b.is_flooded(p)
        {
            return result;
        }
        if let Some(k) = b.improvement(p) {
            if !self.rules().improvement(k).removable {
                return result;
            }
            result.push(RemoveImprovement);
        }
        for action in [RemoveFeature, HarvestResource] {
            if self.harvest_credit(p, action).is_some() {
                result.push(action);
            }
        }
        result
    }
    pub fn worker_clearance(
        &self,
        p: PlotId,
        k: ImprovementKind,
        forecast: bool,
    ) -> Option<Vec<BuilderAction>> {
        if !(self.visible_site(p) || forecast && self.district_expansion_site(p)) {
            return None;
        }
        self.worker_type(k)?;
        let valid = |a: &[_]| {
            economy::projected_improvement_site(self.sim.state(), self.actor, p, k, a, forecast)
                .is_ok()
        };
        if valid(&[]) {
            return Some(vec![]);
        }
        let actions = self.clearings(p);
        for n in 1..=actions.len() {
            for mask in 1..1u32 << actions.len() {
                if mask.count_ones() != n as u32 {
                    continue;
                }
                let plan = actions
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &a)| (mask >> i & 1 == 1).then_some(a))
                    .collect::<Vec<_>>();
                if valid(&plan) {
                    return Some(plan);
                }
            }
        }
        None
    }

    pub fn harvest_credit(&self, p: PlotId, action: BuilderAction) -> Option<Yields> {
        if !self.visible_site(p) && !self.district_expansion_site(p) {
            return None;
        }
        let b = self.sim.state().board();
        let feature = action == BuilderAction::RemoveFeature;
        let harvest = if feature {
            self.rules()
                .feature_removal
                .iter()
                .find(|(f, _)| *f == b.feature(p))?
                .1
        } else if action == BuilderAction::HarvestResource {
            let def = self.rules().resource(b.resource(p)?);
            if !self.sim.state().sees_resource(self.player, def) {
                return None;
            }
            def.harvest?
        } else {
            return None;
        };
        // AI feature removal scales by research and speed. The AI's
        // resource harvest credit instead uses the base definition.
        let mut credit = harvest.yields;
        if feature {
            let factor =
                100 + 9 * economy::actions::progress_percent(self.sim.state(), self.actor) as i32;
            let scale = |n| self.game_speed().adjust(n * factor / 10000) * 100;
            credit.food = scale(credit.food);
            credit.production = scale(credit.production);
            credit.gold = scale(credit.gold);
        }
        Some(credit)
    }

    fn improvement_candidates(&self, p: PlotId, clearing: Option<BuilderAction>) -> BitMask64 {
        let s = self.sim.state();
        let b = s.board();
        let feature = if clearing == Some(BuilderAction::RemoveFeature) {
            c6_rules::Feature::None
        } else {
            b.feature(p)
        };
        let resource = b.resource(p).filter(|&k| {
            clearing != Some(BuilderAction::HarvestResource)
                && s.sees_resource(self.player, self.rules().resource(k))
        });
        self.rules()
            .improvement_candidates(b.terrain(p), b.is_hills(p), feature, resource)
    }

    pub fn can_improve_adjacent(
        &self,
        builder: UnitId,
        plot: PlotId,
        kind: ImprovementKind,
    ) -> bool {
        self.visible_site(plot)
            && c6_sim::movement::infrastructure::can_build_adjacent(
                self.sim.state(),
                self.actor,
                builder,
                plot,
                kind,
            )
    }

    pub fn legal_improvements(&self, builder: UnitId) -> Vec<ImprovementKind> {
        let Some(unit) = self
            .own_unit(builder)
            .filter(|u| u.plot.index() < self.plot_count())
        else {
            return vec![];
        };
        let (r, s) = (self.rules(), self.sim.state());
        self.improvement_candidates(unit.plot, None)
            .iter_ones()
            .map(|i| r.improvements[i].kind)
            .filter(|&k| economy::can_build_improvement(s, self.actor, builder, k).is_ok())
            .collect()
    }

    /// Recheck one existing task without enumerating other improvements.
    pub fn worker_can_improve(
        &self,
        p: PlotId,
        kind: ImprovementKind,
        clearing: Option<BuilderAction>,
        forecast: bool,
    ) -> bool {
        self.worker_clearance(p, kind, forecast)
            .is_some_and(|plan| plan.first().copied() == clearing)
    }

    fn worker_sites(
        &self,
        p: PlotId,
        clearing: Option<BuilderAction>,
        forecast: bool,
    ) -> Vec<ImprovementKind> {
        if !(self.visible_site(p) || forecast && self.district_expansion_site(p)) {
            return vec![];
        }
        let mut candidates = self.improvement_candidates(p, None);
        if clearing.is_some() {
            for &a in &self.clearings(p) {
                candidates.0 |= self.improvement_candidates(p, Some(a)).0;
            }
            let b = self.sim.state().board();
            candidates.0 |= self
                .rules()
                .improvement_candidates(b.terrain(p), b.is_hills(p), c6_rules::Feature::None, None)
                .0;
        }
        candidates
            .iter_ones()
            .map(|i| self.rules().improvements[i].kind)
            .filter(|&k| {
                self.worker_clearance(p, k, forecast)
                    .is_some_and(|plan| plan.is_empty() == clearing.is_none())
            })
            .collect()
    }

    pub fn repairable_improvement(&self, p: PlotId) -> Option<ImprovementKind> {
        if !self.visible_site(p) {
            return None;
        }
        let b = self.sim.state().board();
        let k = b.improvement(p)?;
        (b.is_improvement_pillaged(p)
            && !b.is_flooded(p)
            && !(self.rules().improvement(k).drought_vulnerable
                && self.sim.state().climate().disasters.drought_at(p)))
        .then_some(k)
    }

    /// XP2 values the current Appeal of the owned site, even for a
    /// proposed replacement or repair. Only expose the displayed total.
    pub fn worker_appeal(&self, p: PlotId) -> Option<i32> {
        self.visible_site(p)
            .then(|| progression::parks::appeal(self.sim.state(), p))
    }

    /// City-local improvement bonus used for prospective Appeal tourism.
    pub fn worker_improvement_tourism_percent(&self, p: PlotId) -> Option<i32> {
        let city = self
            .visible_site(p)
            .then(|| self.visible_owning_city(p))??;
        Some(
            Evaluation::for_city_as(self.sim.state(), self.actor, city)
                .sum_i32(
                    c6_rules::TargetKind::City,
                    c6_rules::Channel::ImprovementTourismPercent,
                )
                .max(0),
        )
    }

    /// ValueManager reads the installed plot before the proposed job, even
    /// before Flight. The Mine is the sole zero-scaling stock tourism row.
    pub fn worker_improvement_tourism(&self, p: PlotId, k: ImprovementKind) -> Option<i32> {
        if !self.visible_site(p) {
            return None;
        }
        if !self.rules().content.improvement_enabled(k) {
            return None;
        }
        let d = self.rules().improvement(k);
        if k == c6_core::ImprovementKind::Mine
            || !(d.appeal_tourism
                || d.unconditional_culture_tourism
                || d.culture_tourism_tech.is_some()
                || d.faith_tourism_tech.is_some()
                || d.food_tourism_tech.is_some())
        {
            return Some(0);
        }
        let source = progression::culture::improvement_tourism_source(self.sim.state(), p, k);
        Some(source * (100 + self.worker_improvement_tourism_percent(p)?) / 100)
    }

    pub fn improvement_base_yields(&self, p: PlotId, k: ImprovementKind) -> Option<Yields> {
        if !self.visible_site(p) && !self.district_expansion_site(p) {
            return None;
        }
        if !self.rules().content.improvement_enabled(k) {
            return None;
        }
        let d = self.rules().improvement(k);
        Some(d.yields + economy::improvement_adjacency(self.sim.state(), p, d))
    }

    pub fn builder_charge_cost(&self, kind: UnitKind) -> i32 {
        let extra = if kind == UnitKind::Builder {
            economy::trained_builder_bonus(&Evaluation::for_player(self.sim.state(), self.actor))
        } else {
            0
        };
        economy::current_unit_cost(self.sim.state(), self.actor, kind) / (3 + extra).max(1)
    }

    pub fn city_housing(&self, city: CityId) -> Option<i32> {
        self.player
            .cities
            .contains(&city)
            .then(|| economy::city_housing(self.sim.state(), city))
    }

    pub fn city_net_amenities(&self, city: CityId) -> Option<i32> {
        self.player
            .cities
            .contains(&city)
            .then(|| economy::city_net_amenities(self.sim.state(), city))
    }
}

impl PlayerView<'_> {
    /// Recurrence horizon for a visible, owned site's improvements.
    /// XP2 uses the stored per-severity periods, independent of recent draws,
    /// climate warming and the active/dormant volcano state.
    pub fn improvement_horizon(&self, p: PlotId, turns: i32) -> Option<i32> {
        use c6_rules::disasters::{EVENTS, Source};
        if !self.visible_site(p) && !self.district_expansion_site(p) {
            return None;
        }
        let board = self.sim.state().board();
        let intensity = self.sim.state().climate().disasters.intensity;
        let years = match self.sim.state().turn_limit() {
            0 => self.game_speed().turn_limit(),
            n => n,
        };
        let mut result = turns;
        let mut cap = |source, count: usize, min: usize| {
            if count == 0 {
                return;
            }
            let mut rate = 0i64;
            for event in EVENTS
                .iter()
                .filter(|e| e.source == source && e.severity.index() >= min)
            {
                let frequency = i64::from(event.frequency[intensity as usize]) * 256 / 10;
                // Unconfigured severities retain a -1 period.
                let period = if frequency == 0 {
                    -256
                } else {
                    i64::from(years) * 65536 / frequency
                };
                if period != 0 {
                    rate += 100 * 65536 / period
                }
            }
            rate *= count as i64;
            result = result.min(if rate <= 0 {
                0
            } else {
                (100 * 256 / rate) as i32
            });
        };
        cap(Source::River, board.floodplain_rivers(p).len(), 1);
        // StoreVolcanoData records the one-ring footprint for every ordinary
        // volcano, even a dormant or unseen one. Wonders have a separate list.
        let neighbors = board.geometry().neighbors_raw(p);
        let volcanoes = self
            .sim
            .state()
            .climate()
            .disasters
            .volcanoes
            .iter()
            .filter(|v| v.wonder.is_none() && (v.plot == p || neighbors.contains(&v.plot)))
            .count();
        cap(Source::Volcano, volcanoes, 0);
        Some(result)
    }
}
