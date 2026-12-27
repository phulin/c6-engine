//! Construction choices, formation orders and Faith costs.
use super::*;

/// The recurring city output and its immutable source. A forecast cannot
/// outlive the observation, or be applied to another city.
#[derive(Clone, Copy)]
pub struct ProductionForecast<'a> {
    view: &'a PlayerView<'a>,
    city: &'a City,
    yields: Yields,
    net_amenities: i32,
}
impl<'a> ProductionForecast<'a> {
    pub fn city(self) -> &'a City {
        self.city
    }
    /// Specialty districts already placed and the current population limit.
    pub fn district_capacity(self) -> economy::DistrictCapacity {
        economy::district_capacity(self.view.rules, self.view.state, self.city)
    }
    pub fn net_amenities(self) -> i32 {
        self.net_amenities
    }
    pub fn yields(self) -> Yields {
        self.yields
    }
    pub fn turns(self, item: ProductionItem) -> Option<i32> {
        self.turns_with_bonus(item, 0)
    }
    pub fn unit_turns_with_bonus(self, unit: c6_core::UnitKind, percent: u8) -> Option<i32> {
        self.turns_with_bonus(ProductionItem::Unit(unit), percent)
    }
    /// A future building may still require a district, prerequisite or
    /// research. Only production_cost and actual orders test readiness.
    pub fn prospective_building(self, kind: c6_core::BuildingKind) -> Option<ProductionItem> {
        economy::forecast_building(self.view.rules, self.view.state, self.city, kind)
    }

    /// GetTurnsLeft for an unplaced prerequisite, without attributing a
    /// specific plot's river or natural wonder to it.
    pub fn unplaced_district_turns(self, kind: c6_core::DistrictKind) -> Option<i32> {
        self.view.rules.districts.get(kind.index())?;
        self.estimate(
            ProductionItem::District {
                kind,
                plot: PlotId::NONE,
            },
            0,
        )
    }

    fn turns_with_bonus(self, item: ProductionItem, percent: u8) -> Option<i32> {
        self.view.production_city(self.city.id, item)?;
        self.estimate(item, percent)
    }
    fn estimate(self, item: ProductionItem, percent: u8) -> Option<i32> {
        let v = self.view;
        let c = self.city;
        // Only major civilizations have an envoy schedule. Their Militaristic
        // and Industrial flats and Kilwa percentages depend on the candidate.
        let rate = if v.player.kind == PlayerKind::Major {
            economy::production_yield(v.rules, v.state, c.id, item)
        } else {
            self.yields.production
        };
        economy::production_turns_with_bonus(v.rules, v.state, c, item, rate, percent)
    }
}

impl<'a> PlayerView<'a> {
    pub fn base_upgrade_price(&self, old: c6_core::UnitKind) -> Option<i64> {
        economy::actions::base_upgrade_price(self.rules, self.state, self.actor, old)
    }
    pub fn faith_unit_cost(&self, city: CityId, unit: c6_core::UnitKind) -> Option<i64> {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        economy::faith_purchase_cost_hundredths(self.rules, self.state, city, unit).ok()
    }

    pub fn faith_formation_cost(
        &self,
        city: CityId,
        kind: c6_core::UnitKind,
        rank: c6_rules::MilitaryFormation,
    ) -> Option<i64> {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        economy::faith_order_cost(
            self.rules,
            self.state,
            city,
            ProductionItem::Formation { kind, rank },
        )
        .ok()
    }

    pub fn faith_district_cost(
        &self,
        city: CityId,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<i64> {
        economy::faith_district_cost(self.rules, self.state, self.actor, city, kind, plot)
    }

    pub fn faith_building_cost(
        &self,
        city: CityId,
        building: c6_core::BuildingKind,
    ) -> Option<i64> {
        progression::religion::benefits::building_cost(
            self.rules, self.state, self.actor, city, building,
        )
        .ok()
    }

    pub fn producible_items(&self, city: CityId) -> Vec<ProductionItem> {
        self.iter_producible_items(city).collect()
    }

    /// Repairs, trainable units and constructible buildings, in menu order.
    pub fn iter_city_construction(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = ProductionItem> + '_ {
        use ProductionItem::*;
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let allowed = move |item: &ProductionItem| {
                    economy::can_produce(self.rules, self.state, city, *item).is_ok()
                };
                let repairs = c.districts.iter().copied().map(RepairDistrict).chain(
                    c.pillaged_buildings
                        .iter_ones()
                        .map(|i| RepairBuilding(self.rules.buildings[i].kind)),
                );
                let uniques = self
                    .player
                    .unique_units
                    .iter_ones()
                    .filter_map(|i| self.rules.units.get(i))
                    .filter(|d| d.flags.unique && d.trainable())
                    .map(|d| d.kind);
                let units = self.rules.trainable_units.iter().copied().chain(uniques);
                let ranks = economy::training_ranks(self.rules, self.state, c);
                repairs
                    .chain(units.flat_map(move |kind| {
                        std::iter::once(Unit(kind)).chain(
                            ranks
                                .into_iter()
                                .flatten()
                                .map(move |rank| Formation { kind, rank }),
                        )
                    }))
                    .chain(self.rules.buildings.iter().map(|b| Building(b.kind)))
                    .filter(allowed)
            })
    }

    pub fn iter_district_sites(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| economy::district_sites(self.rules, self.state, c, self.player))
    }

    /// Every legal site of this wonder in clockwise city-ring order.
    pub fn iter_wonder_plots(
        &self,
        city: CityId,
        kind: c6_core::WonderKind,
    ) -> impl Iterator<Item = PlotId> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| economy::wonder_plots(self.rules, self.state, c, self.player, kind))
    }

    /// One representative legal site per district and wonder.
    pub fn iter_producible_items(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let projects = self
                    .rules
                    .projects
                    .iter()
                    .map(|p| ProductionItem::Project(p.kind))
                    .filter(move |item| {
                        economy::can_produce(self.rules, self.state, city, *item).is_ok()
                    });
                self.iter_city_construction(city)
                    .chain(economy::district_sites(
                        self.rules,
                        self.state,
                        c,
                        self.player,
                    ))
                    .chain(economy::wonder_sites(
                        self.rules,
                        self.state,
                        c,
                        self.player,
                    ))
                    .chain(projects)
            })
    }
}

impl<'a> PlayerView<'a> {
    /// Unlocked successor before the treasury, location and movement checks.
    pub fn upgrade_target(&self, unit: UnitId) -> Option<c6_core::UnitKind> {
        let u = self.own_unit(unit)?;
        if self.player().kind == c6_state::PlayerKind::Barbarian {
            return None;
        }
        economy::available_upgrade(self.rules, self.player(), u.kind)
    }

    /// The economic controller evaluates affordability before the command
    /// manager rejects a spent unit. Only return terms for the acting seat.
    pub fn upgrade_terms(&self, unit: UnitId) -> Option<i64> {
        economy::actions::upgrade_terms(self.rules, self.state, self.actor, unit)
            .ok()
            .map(|plan| plan.gold_cost_hundredths)
    }

    /// Legal replacement and its current treasury debit in hundredths of gold.
    pub fn upgrade_quote(&self, unit: UnitId) -> Option<(c6_core::UnitKind, i64)> {
        let plan =
            economy::actions::prepare_upgrade(self.rules, self.state, self.actor, unit).ok()?;
        Some((plan.next_kind, plan.gold_cost_hundredths))
    }

    /// Per-turn accumulation after current military demand, before industry.
    pub fn net_military_supply(&self, resource: c6_core::ResourceKind) -> Option<i32> {
        self.rules.resources.get(resource.index())?;
        let gross = *self.strategic_accumulation().get(resource.index())?;
        let demand = self
            .owned_units()
            .map(|(_, u)| self.rules.unit(u.kind))
            .filter(|d| d.prereq_resource == Some(resource))
            .map(|d| i32::from(d.resource_upkeep))
            .sum::<i32>();
        Some(gross - demand)
    }

    pub fn free_city_power(&self, city: CityId) -> Option<i32> {
        let c = self
            .state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(economy::power::free_power(self.rules, self.state, c))
    }

    pub fn strategic_accumulation(&self) -> [i32; 64] {
        economy::stockpile::accumulation(self.rules, self.state, self.player)
    }

    pub fn aerodrome_capacity(&self, city: CityId) -> Option<(i32, i32)> {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        combat::air::aerodrome_capacity(self.rules, self.state, city)
    }
    pub fn trained_copies(&self, city: CityId, kind: c6_core::UnitKind) -> Option<i32> {
        use c6_sim::modifiers::{EvalContext, has_flag};
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        let def = self.rules.units.get(kind.index())?;
        Some(
            1 + i32::from(
                def.domain == c6_rules::Domain::Sea
                    && has_flag(
                        self.rules,
                        self.state,
                        c6_rules::RuleFlag::DoubleNavalTraining,
                        &EvalContext::for_city(self.actor, city),
                    ),
            ),
        )
    }
    pub fn unit_maintenance_discount(&self) -> i32 {
        use c6_sim::modifiers::{EvalContext, sum_i32};
        sum_i32(
            self.rules,
            self.state,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::MaintenanceDiscount,
            &EvalContext::for_player(self.actor),
        )
    }
    pub fn coastal_city(&self, city: CityId) -> bool {
        self.state
            .cities()
            .get(city)
            .is_some_and(|c| c.owner == self.actor && self.state.board().is_coastal_land(c.plot))
    }
    pub fn current_loyalty_rate_q8(&self, city: CityId) -> Option<i32> {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(diplomacy::loyalty::loyalty_per_turn_q8(
            self.rules,
            self.state,
            self.runtime,
            city,
        ))
    }
    pub fn can_train_naval(&self, city: CityId) -> bool {
        self.state.cities().get(city).is_some_and(|c| {
            c.owner == self.actor && economy::can_train_naval(self.rules, self.state, c)
        })
    }

    /// Terrain, occupancy and working-city checks without the district's
    /// tech, civic, clearance research or population requirements.
    pub fn district_site_valid(
        &self,
        city: CityId,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> bool {
        let Some(c) = self
            .state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
        else {
            return false;
        };
        let Some(d) = self.rules.districts.get(kind.index()) else {
            return false;
        };
        c.territory.contains(&plot)
            && plot != c.plot
            && self.is_visible(plot)
            && self.distance(c.plot, plot) <= economy::CITY_WORK_RADIUS
            && !self.state.board().has_structure(plot)
            && !self.state.in_park(plot)
            && economy::forecast_district_terrain(self.rules, self.state, c, self.player, d, plot)
                .is_ok()
    }

    /// Production estimate for owned terrain before an unlock. Orders
    /// must still pass the full city eligibility query.
    pub fn district_forecast_cost(
        &self,
        city: CityId,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<i32> {
        if !self.district_site_valid(city, kind, plot)
            || self.state.board().natural_wonder(plot).is_some()
        {
            return None;
        }
        let c = self.state.cities().get(city)?;
        let d = self.rules.district(kind);
        if d.cost <= 0
            || !economy::district_limit_allows(self.rules, self.state, self.player, kind)
            || d.unique && !self.player.unique_districts.contains(kind.index())
            || self
                .rules
                .leader(self.player.leader)
                .is_some_and(|leader| leader.district(kind) != kind)
            || c.districts
                .iter()
                .filter_map(|&id| self.own_district(id))
                .any(|built| {
                    d.exclusive_with == Some(built.kind) || !d.repeatable && built.kind == kind
                })
        {
            return None;
        }
        Some(economy::city_production_cost_hundredths(
            self.rules,
            self.state,
            c,
            ProductionItem::District { kind, plot },
        ))
    }

    pub fn district_site_housing(&self, kind: c6_core::DistrictKind, plot: PlotId) -> Option<i32> {
        let d = self.rules.districts.get(kind.index())?;
        if plot.index() >= self.plot_count()
            || !self.is_visible(plot)
            || self.state.board().owner(plot) != Some(self.actor)
        {
            return None;
        }
        let bonus = if d.appeal_housing.is_empty() {
            0
        } else {
            let appeal = progression::parks::appeal(self.rules, self.state, plot);
            d.appeal_housing
                .iter()
                .find(|(minimum, _)| appeal >= *minimum)
                .map_or(0, |(_, n)| *n)
        };
        Some(d.housing + bonus)
    }

    pub fn owns_wonder_in(&self, city: CityId) -> bool {
        self.state.cities().get(city).is_some_and(|c| {
            c.owner == self.actor
                && c.territory.iter().any(|&plot| {
                    self.state
                        .board()
                        .wonder(plot)
                        .is_some_and(|kind| self.state.wonder_city(kind) == Some(city))
                })
        })
    }

    pub fn own_city_defense(&self, city: CityId) -> Option<i32> {
        self.own_city_defense_profile(city)
            .map(|(defense, _)| defense)
    }

    /// Includes suspended sites and pillaged districts owned by this seat.
    pub fn own_district_at(&self, plot: PlotId) -> Option<&'a c6_state::District> {
        if plot.index() >= self.plot_count() {
            return None;
        }
        self.own_district(self.state.board().district(plot)?)
    }

    pub fn own_district(&self, id: c6_core::DistrictId) -> Option<&'a c6_state::District> {
        let d = self.state.districts().get(id)?;
        self.state
            .cities()
            .get(d.city)
            .filter(|c| c.owner == self.actor)?;
        Some(d)
    }

    /// Current district output before contributions from its buildings.
    pub fn own_district_yields(&self, id: c6_core::DistrictId) -> Option<Yields> {
        use c6_sim::modifiers::{self, EvalContext};
        let d = self.own_district(id)?;
        if !d.completed || d.pillaged {
            return Some(Yields::ZERO);
        }
        let mut ctx = EvalContext::for_city(self.actor, d.city);
        ctx.plot = Some(d.plot);
        let pct = modifiers::sum_i32(
            self.rules,
            self.state,
            c6_rules::TargetKind::City,
            c6_rules::Channel::DistrictAdjacencyPercent,
            &ctx,
        );
        Some(
            self.district_site_yields(d.kind, d.plot)?
                .scale_percent(pct),
        )
    }

    fn production_city(&self, city: CityId, item: ProductionItem) -> Option<&'a City> {
        let c = self
            .state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        use ProductionItem::*;
        let valid = match item {
            District { kind, plot } => {
                kind.index() < self.rules.districts.len() && c.territory.contains(&plot)
            }
            Wonder { kind, plot } => {
                kind.index() < self.rules.wonders.len() && c.territory.contains(&plot)
            }
            Unit(k) | Formation { kind: k, .. } => k.index() < self.rules.units.len(),
            Building(k) | RepairBuilding(k) => k.index() < self.rules.buildings.len(),
            Project(k) => k.index() < self.rules.projects.len(),
            RepairDistrict(id) => c.districts.contains(&id),
        };
        valid.then_some(c)
    }

    /// Permanent type restrictions for this seat, before research, city and stock checks.
    pub fn trainable_unit_type(&self, kind: c6_core::UnitKind) -> bool {
        economy::trainable_unit_type(self.rules, self.player, kind)
    }

    /// Era used by promotion-class training policies, including start-era fallback.
    pub fn unit_training_era(&self, kind: c6_core::UnitKind) -> c6_rules::Era {
        self.rules.unit(kind).training_era(self.state.start_era())
    }

    /// Check the unit type and naval access for a combat production forecast.
    /// Does not authorize an order. Live training still requires all prerequisites.
    pub fn potential_combat_unit(&self, city: CityId, kind: c6_core::UnitKind) -> bool {
        self.own_city(city).is_some()
            && self.trainable_unit_type(kind)
            && self.rules.unit(kind).is_combat()
            && (self.rules.unit(kind).domain != c6_rules::Domain::Sea || self.can_train_naval(city))
    }

    /// Read research rates and recurring outputs in one budget pass,
    /// preserving the order of owned cities.
    pub fn research_and_production(&self) -> (Yields, Vec<ProductionForecast<'_>>) {
        let mut cities = Vec::with_capacity(self.player.cities.len());
        let rates = economy::treasury::research_with_cities(
            self.rules,
            self.stock_ids,
            self.state,
            self.actor,
            |id, yields, net_amenities| {
                if let Some(city) = self.own_city(id) {
                    cities.push(ProductionForecast {
                        view: self,
                        city,
                        yields,
                        net_amenities,
                    });
                }
            },
        );
        (rates, cities)
    }

    /// Estimate at this city's current output even if prerequisites are
    /// pending. Use production_cost separately for start eligibility.
    pub fn production_turns(&self, city: CityId, item: ProductionItem) -> Option<i32> {
        let c = self.production_city(city, item)?;
        economy::production_turns(
            self.rules,
            self.state,
            c,
            item,
            economy::production_yield(self.rules, self.state, city, item),
        )
    }

    /// Unit construction forecast including a prospective production bonus.
    pub fn unit_turns_with_bonus(
        &self,
        city: CityId,
        unit: c6_core::UnitKind,
        percent: u8,
    ) -> Option<i32> {
        let item = ProductionItem::Unit(unit);
        let c = self.production_city(city, item)?;
        economy::production_turns_with_bonus(
            self.rules,
            self.state,
            c,
            item,
            economy::production_yield(self.rules, self.state, city, item),
            percent,
        )
    }

    /// Cost in hundredths of production for an item that can start now.
    pub fn production_cost(&self, city: CityId, item: ProductionItem) -> Option<i32> {
        let c = self.production_city(city, item)?;
        economy::can_produce(self.rules, self.state, city, item).ok()?;
        Some(economy::city_production_cost_hundredths(
            self.rules, self.state, c, item,
        ))
    }

    pub fn district_site_yields(
        &self,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<Yields> {
        if kind.index() >= self.rules.districts.len()
            || plot.index() >= self.plot_count()
            || !self.is_visible(plot)
            || self.state.board().owner(plot) != Some(self.actor)
        {
            return None;
        }
        Some(economy::district_adjacency_yields(
            self.rules, self.state, kind, plot,
        ))
    }

    /// Net changes to neighboring improvements, including thresholds
    /// such as one yield for every two adjacent districts.
    pub fn district_neighbor_change(
        &self,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<Yields> {
        self.rules.districts.get(kind.index())?;
        if plot.index() >= self.plot_count()
            || !self.is_visible(plot)
            || self.state.board().owner(plot) != Some(self.actor)
        {
            return None;
        }
        let mut delta = Yields::ZERO;
        for n in self
            .neighbors(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            let Some(m) = self.remembered_plot(n) else {
                continue;
            };
            if !self.is_visible(n)
                || m.owner() != Some(self.actor)
                || m.improvement.is_none()
                || m.improvement_pillaged
            {
                continue;
            }
            let d = self.rules.improvement(m.improvement);
            delta += economy::improvement_adjacency_with_site(
                self.rules,
                self.state,
                n,
                d,
                Some((plot, kind)),
            ) - economy::improvement_adjacency(self.rules, self.state, n, d);
        }
        Some(delta)
    }

    pub fn city_tourism(&self, city: CityId) -> Option<i32> {
        self.own_city(city)?;
        progression::culture::city_tourism_per_turn(self.rules, self.state, city)
    }

    /// Count visible, passable plots assigned to this city in its three rings.
    /// An optional building modifier restricts this to plots satisfying its
    /// actual placement condition. No worker assignment is required.
    pub fn city_plot_count(
        &self,
        city: CityId,
        effect: Option<(c6_core::BuildingKind, usize)>,
    ) -> Option<i32> {
        use c6_sim::modifiers::{self, EvalContext};
        self.own_city(city)?;
        let predicate = if let Some((kind, index)) = effect {
            let m = self
                .rules
                .buildings
                .get(kind.index())?
                .modifiers
                .get(index)?;
            if m.target != c6_rules::TargetKind::Plot || m.channel != c6_rules::Channel::YieldFlat {
                return None;
            }
            Some(&m.predicate)
        } else {
            None
        };
        let board = self.state.board();
        let mut ctx = EvalContext::for_city(self.actor, city);
        Some(
            self.city_radius(city)
                .filter(|&p| {
                    if self.visible_owning_city(p) != Some(city)
                        || board.blocked_feature(p)
                        || board.terrain(p) == c6_rules::Terrain::Mountain
                    {
                        return false;
                    }
                    ctx.plot = Some(p);
                    predicate.is_none_or(|test| {
                        modifiers::predicate_matches(self.rules, self.state, &ctx, test)
                    })
                })
                .count() as i32,
        )
    }

    /// Project the building's own yield, prior to specialist reassignment.
    pub fn building_output(&self, city: CityId, kind: c6_core::BuildingKind) -> Option<Yields> {
        use c6_rules::{
            Channel::*, DistrictCopy, DistrictRole, ModifierOp, Predicate, TargetKind::City,
        };
        use c6_sim::modifiers::{self, EvalContext};
        let c = self
            .state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        let b = self.rules.buildings.get(kind.index())?;
        let mut y = b.yields;
        let mut ctx = EvalContext::for_city(self.actor, city);
        let flat = |channel, ctx: &EvalContext| {
            modifiers::sum_i32(self.rules, self.state, City, channel, ctx)
        };
        let local = modifiers::sum_yields(self.rules, self.state, City, LocalYieldPercent, &ctx);
        let pct =
            flat(YieldPercent, &ctx) + economy::amenity_modifiers(self.city_net_amenities(city)?).1;
        let role = self.rules.district(b.district).role;
        if let Some(d) = c
            .districts
            .iter()
            .filter_map(|&id| self.own_district(id))
            .find(|d| d.completed && self.rules.district(d.kind).role == role)
        {
            ctx.plot = Some(d.plot);
            let adj = self
                .district_site_yields(d.kind, d.plot)?
                .scale_percent(flat(DistrictAdjacencyPercent, &ctx));
            let mut bonus = Yields::ZERO;
            match b.district_copy.as_ref() {
                Some(DistrictCopy::ScienceToFaith) => bonus.faith = adj.science,
                Some(DistrictCopy::GoldToProduction) => bonus.production = adj.gold,
                Some(DistrictCopy::ProductionToProduction) => bonus.production = adj.production,
                None => {}
            }
            ctx.adjacency = match role {
                DistrictRole::Campus => adj.science,
                DistrictRole::HolySite => adj.faith,
                DistrictRole::CommercialHub => adj.gold,
                DistrictRole::TheaterSquare => adj.culture,
                _ => 0,
            } / 100;
            y = y.scale_percent(flat(BuildingYieldPercent, &ctx));
            y += bonus;
        }
        for m in &b.modifiers {
            if m.channel == YieldFlat
                && m.target == City
                && (m.predicate == Predicate::Always
                    || (m.predicate == Predicate::CityPowered && c.fully_powered(self.rules)))
                && let ModifierOp::AddYields(extra) = m.op
            {
                y += extra;
            }
        }
        let apply = |n: i32, m: i32| n * (100 + m).max(0) / 100;
        y.food = apply(y.food, local.food);
        y.production = apply(y.production, pct + local.production);
        y.gold = apply(y.gold, pct + local.gold);
        y.culture = apply(y.culture, pct + local.culture);
        y.faith = apply(y.faith, pct + local.faith);
        y.science = apply(y.science, pct + local.science);
        Some(y)
    }

    pub fn iter_city_projects(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.rules
            .projects
            .iter()
            .map(|p| ProductionItem::Project(p.kind))
            .filter(move |item| self.production_cost(city, *item).is_some())
    }

    pub fn city_radius(&self, city: CityId) -> impl Iterator<Item = PlotId> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| self.state.board().geometry().city_plots(c.plot))
    }

    pub fn has_great_people_available(&self) -> bool {
        c6_rules::GreatPersonClass::TIMELINE
            .into_iter()
            .any(|k| self.state.great_people().offer(k).is_some())
    }

    pub fn game_progress_percent(&self) -> i32 {
        let tech = self.player.techs.count() as usize * 100 / self.rules.techs.len().max(1);
        let civic = self.player.civics.count() as usize * 100 / self.rules.civics.len().max(1);
        tech.max(civic).min(100) as i32
    }
}

impl PlayerView<'_> {
    /// Tourism generated by works held by this city, including theming.
    pub fn work_tourism(&self, city: CityId) -> Option<i32> {
        let city = self.own_city(city)?;
        Some(progression::works::owner_output(self.rules, self.state, city).1)
    }
}
