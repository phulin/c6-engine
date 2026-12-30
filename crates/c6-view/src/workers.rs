//! Owned-site queries for planning construction before a builder arrives.
use super::*;
use c6_sim::BuilderAction;
use c6_sim::modifiers::EvalContext;

impl PlayerView<'_> {
    pub fn worker_plots(&self, city: CityId) -> Vec<PlotId> {
        let Some(c) = self
            .world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
        else {
            return vec![];
        };
        self.world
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
            && self.world.state().board().owner(p) == Some(self.actor)
    }

    /// Future builder actions use the same territory and placement checks as execution.
    /// Do not project a harvest, feature clearing or replacement onto a resource.
    pub fn worker_improvements_at(&self, p: PlotId) -> Vec<ImprovementKind> {
        self.worker_sites(p, None, false)
    }

    /// Check Plot clears the existing improvement first, then a blocking
    /// feature, and only harvests a resource on a featureless tile.
    pub fn worker_clearing(&self, p: PlotId) -> Option<(BuilderAction, Vec<ImprovementKind>)> {
        self.clearing(p, false)
    }
    /// Forecasts allow a future unlock, never an unowned or unseen tile.
    pub fn worker_prospects(
        &self,
        p: PlotId,
    ) -> (
        Vec<ImprovementKind>,
        Option<(BuilderAction, Vec<ImprovementKind>)>,
    ) {
        (self.worker_sites(p, None, true), self.clearing(p, true))
    }
    fn clearing(&self, p: PlotId, forecast: bool) -> Option<(BuilderAction, Vec<ImprovementKind>)> {
        if !self.visible_site(p) {
            return None;
        }
        let b = self.world.state().board();
        let action = if let Some(k) = b.improvement(p) {
            if !self.rules().improvement(k).removable
                || self.world.state().fallout(p) > 0
                || b.is_flooded(p)
            {
                return None;
            }
            BuilderAction::RemoveImprovement
        } else {
            // Lakes are a terrain marker here, not a removable feature.
            let feature = !matches!(
                b.feature(p),
                c6_rules::Feature::None | c6_rules::Feature::Lake
            );
            if !feature
                && !b.resource(p).is_some_and(|k| {
                    self.world
                        .state()
                        .sees_resource(self.player, self.rules().resource(k))
                })
            {
                return None;
            }
            let action = if feature {
                BuilderAction::RemoveFeature
            } else {
                BuilderAction::HarvestResource
            };
            if forecast {
                self.harvest_credit(p, action)?;
            } else {
                economy::actions::harvest_at(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    p,
                    action,
                )
                .ok()?;
            }
            action
        };
        let replacements = self.worker_sites(p, Some(action), forecast);
        (!replacements.is_empty()).then_some((action, replacements))
    }

    /// Definition-based AI valuation, independent of current harvest legality.
    pub fn harvest_credit(&self, p: PlotId, action: BuilderAction) -> Option<Yields> {
        if !self.visible_site(p) {
            return None;
        }
        let b = self.world.state().board();
        let feature = action == BuilderAction::RemoveFeature;
        let harvest = if feature {
            self.rules()
                .feature_removal
                .iter()
                .find(|(f, _)| *f == b.feature(p))?
                .1
        } else if action == BuilderAction::HarvestResource {
            let def = self.rules().resource(b.resource(p)?);
            if !self.world.state().sees_resource(self.player, def) {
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
            let factor = 100
                + 9 * economy::actions::progress_percent(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                ) as i32;
            let scale = |n| self.game_speed().adjust(n * factor / 10000) * 100;
            credit.food = scale(credit.food);
            credit.production = scale(credit.production);
            credit.gold = scale(credit.gold);
        }
        Some(credit)
    }

    fn worker_sites(
        &self,
        p: PlotId,
        clearing: Option<BuilderAction>,
        forecast: bool,
    ) -> Vec<ImprovementKind> {
        if !self.visible_site(p) {
            return vec![];
        }
        let ids = self.stock_ids;
        self.rules()
            .improvements
            .iter()
            .filter(|d| {
                if d.engineer_only
                    || d.adjacent_build
                    || d.exclusive_builder.is_some_and(|u| u != ids.builder)
                {
                    return false;
                }
                economy::projected_improvement_site(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    p,
                    d.kind,
                    clearing,
                    forecast,
                )
                .is_ok()
            })
            .map(|d| d.kind)
            .collect()
    }

    pub fn repairable_improvement(&self, p: PlotId) -> Option<ImprovementKind> {
        if !self.visible_site(p) {
            return None;
        }
        let b = self.world.state().board();
        let k = b.improvement(p)?;
        (b.is_improvement_pillaged(p)
            && !b.is_flooded(p)
            && !(self.rules().improvement(k).drought_vulnerable
                && self.world.state().climate().disasters.drought_at(p)))
        .then_some(k)
    }

    /// XP2 values the current Appeal of the owned site, even for a
    /// proposed replacement or repair. Only expose the displayed total.
    pub fn worker_appeal(&self, p: PlotId) -> Option<i32> {
        self.visible_site(p)
            .then(|| progression::parks::appeal(self.rules(), self.world.state(), p))
    }

    /// City-local improvement bonus used for prospective Appeal tourism.
    pub fn worker_improvement_tourism_percent(&self, p: PlotId) -> Option<i32> {
        let city = self
            .visible_site(p)
            .then(|| self.visible_owning_city(p))??;
        Some(
            c6_sim::modifiers::sum_i32(
                self.rules(),
                self.world.state(),
                c6_rules::TargetKind::City,
                c6_rules::Channel::ImprovementTourismPercent,
                &EvalContext::for_city(self.actor, city),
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
        let d = self.rules().improvements.get(k.index())?;
        if k == self.stock_ids.mine
            || !(d.appeal_tourism
                || d.unconditional_culture_tourism
                || d.culture_tourism_tech.is_some()
                || d.faith_tourism_tech.is_some()
                || d.food_tourism_tech.is_some())
        {
            return Some(0);
        }
        let source = progression::culture::improvement_tourism_source(
            self.rules(),
            self.world.state(),
            p,
            k,
        );
        Some(source * (100 + self.worker_improvement_tourism_percent(p)?) / 100)
    }

    pub fn improvement_base_yields(&self, p: PlotId, k: ImprovementKind) -> Option<Yields> {
        if !self.visible_site(p) {
            return None;
        }
        let d = self.rules().improvements.get(k.index())?;
        Some(d.yields + economy::improvement_adjacency(self.rules(), self.world.state(), p, d))
    }

    pub fn builder_charge_cost(&self) -> i32 {
        let extra = economy::trained_builder_bonus(
            self.rules(),
            self.world.state(),
            &EvalContext::for_player(self.actor),
        );
        economy::production_cost_hundredths(
            self.rules(),
            self.world.state(),
            self.actor,
            ProductionItem::Unit(self.stock_ids.builder),
        ) / 100
            / (i32::from(self.rules().unit(self.stock_ids.builder).charges) + extra).max(1)
    }

    /// Current food rates and displayed timers, before any pending builds.
    pub fn city_growth(&self, city: CityId) -> Option<economy::GrowthForecast> {
        self.own_city(city)?;
        economy::growth_forecast(self.rules(), self.world.state(), city)
    }

    pub fn city_housing(&self, city: CityId) -> Option<i32> {
        self.player
            .cities
            .contains(&city)
            .then(|| economy::city_housing(self.rules(), self.world.state(), city))
    }

    /// Current grants before the next resource and park updates.
    pub fn city_amenities(&self, city: CityId) -> Option<economy::CityAmenities> {
        self.own_city(city)?;
        Some(economy::city_amenities(
            self.rules(),
            self.world.state(),
            city,
        ))
    }

    pub fn city_net_amenities(&self, city: CityId) -> Option<i32> {
        self.player
            .cities
            .contains(&city)
            .then(|| economy::city_net_amenities(self.rules(), self.world.state(), city))
    }
}

impl PlayerView<'_> {
    /// Recurrence horizon for a visible, owned site's improvements.
    /// XP2 uses the stored per-severity periods, independent of recent draws,
    /// climate warming and the active/dormant volcano state.
    pub fn improvement_horizon(&self, p: PlotId, turns: i32) -> Option<i32> {
        use c6_rules::disasters::{EVENTS, Source};
        if !self.visible_site(p) {
            return None;
        }
        let board = self.world.state().board();
        let intensity = self.world.state().climate().disasters.intensity;
        let years = match self.world.state().turn_limit() {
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
        let volcanoes = self
            .neighbors(p)
            .into_iter()
            .filter(|&n| {
                n.is_some()
                    && self.is_visible(n)
                    && board.feature(n) == c6_rules::Feature::Volcano
                    && board.natural_wonder(n).is_none()
            })
            .count();
        cap(Source::Volcano, volcanoes, 0);
        Some(result)
    }
}

impl PlayerView<'_> {
    /// Current gross empire income in ticks of 1/256.
    pub fn income_q8(&self) -> economy::IncomeQ8 {
        economy::treasury::income_with_production(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
            |_, _, _, _| {},
        )
    }

    pub fn research_yields(&self) -> Yields {
        economy::treasury::research_yields(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
        )
    }
}
