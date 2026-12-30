//! Construction choices, formation orders and Faith costs.
use super::*;

/// The recurring city output and its immutable source. A forecast cannot
/// outlive the observation, or be applied to another city.
#[derive(Clone, Copy)]
pub struct ProductionForecast<'a> {
    view: &'a PlayerView<'a>,
    city: &'a City,
    yields: Yields,
    production_q8: i64,
    net_amenities: i32,
}
impl<'a> ProductionForecast<'a> {
    pub fn city(self) -> &'a City {
        self.city
    }
    /// Specialty districts already placed and the current population limit.
    pub fn district_capacity(self) -> economy::DistrictCapacity {
        economy::district_capacity(self.view.rules(), self.view.world.state(), self.city)
    }
    pub fn net_amenities(self) -> i32 {
        self.net_amenities
    }
    pub fn yields(self) -> Yields {
        self.yields
    }
    pub fn building_output_before_happiness(self, kind: c6_core::BuildingKind) -> Option<Yields> {
        economy::building_output_before_happiness(
            self.view.rules(),
            self.view.world.state(),
            self.city.id,
            kind,
        )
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
        economy::forecast_building(self.view.rules(), self.view.world.state(), self.city, kind)
    }

    /// GetTurnsLeft for an unplaced prerequisite, without attributing a
    /// specific plot's river or natural wonder to it.
    pub fn unplaced_district_turns(self, kind: c6_core::DistrictKind) -> Option<i32> {
        self.view.rules().districts.get(kind.index())?;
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
        if v.player.kind == PlayerKind::Major {
            economy::forecast_turns(v.rules(), v.world.state(), c, item, percent)
        } else {
            economy::production_turns_q8(
                v.rules(),
                v.world.state(),
                c,
                item,
                self.production_q8,
                percent,
            )
        }
    }
}

impl<'a> PlayerView<'a> {
    pub fn base_upgrade_price(&self, old: c6_core::UnitKind) -> Option<i64> {
        economy::actions::base_upgrade_price(self.rules(), self.world.state(), self.actor, old)
    }
    /// Preview the city majority, placement, charges and promotion grants
    /// without drawing a random proposal or consuming Faith.
    pub fn religious_purchase(
        &self,
        city: CityId,
        unit: c6_core::UnitKind,
    ) -> Option<economy::ReligiousPurchase> {
        economy::religious_purchase(self.rules(), self.world.state(), self.actor, city, unit)
    }

    pub fn faith_unit_cost(&self, city: CityId, unit: c6_core::UnitKind) -> Option<i64> {
        self.faith_price(city, ProductionItem::Unit(unit))
    }
    fn faith_price(&self, city: CityId, item: ProductionItem) -> Option<i64> {
        economy::Currency::Faith
            .quote(self.rules(), self.world.state(), self.actor, city, item)
            .ok()
    }

    pub fn faith_formation_cost(
        &self,
        city: CityId,
        kind: c6_core::UnitKind,
        rank: c6_rules::MilitaryFormation,
    ) -> Option<i64> {
        self.faith_price(city, ProductionItem::Formation { kind, rank })
    }

    pub fn faith_district_cost(
        &self,
        city: CityId,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<i64> {
        self.faith_price(city, ProductionItem::District { kind, plot })
    }

    pub fn faith_building_cost(
        &self,
        city: CityId,
        building: c6_core::BuildingKind,
    ) -> Option<i64> {
        self.faith_price(city, ProductionItem::Building(building))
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
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let allowed = move |item: &ProductionItem| {
                    economy::can_produce(self.rules(), self.world.state(), city, *item).is_ok()
                };
                let repairs = c.districts.iter().copied().map(RepairDistrict).chain(
                    c.pillaged_buildings
                        .iter_ones()
                        .map(|i| RepairBuilding(self.rules().buildings[i].kind)),
                );
                let uniques = self
                    .player
                    .unique_units
                    .iter_ones()
                    .filter_map(|i| self.rules().units.get(i))
                    .filter(|d| d.flags.unique && d.trainable())
                    .map(|d| d.kind);
                let units = self.rules().trainable_units.iter().copied().chain(uniques);
                let ranks = economy::training_ranks(self.rules(), self.world.state(), c);
                repairs
                    .chain(units.flat_map(move |kind| {
                        std::iter::once(Unit(kind)).chain(
                            ranks
                                .into_iter()
                                .flatten()
                                .map(move |rank| Formation { kind, rank }),
                        )
                    }))
                    .chain(self.rules().buildings.iter().map(|b| Building(b.kind)))
                    .filter(allowed)
            })
    }

    pub fn iter_district_sites(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                economy::district_sites(self.rules(), self.world.state(), c, self.player)
            })
    }

    /// Current result of a location-bearing build operation. The plot on
    /// an existing wonder remains its original construction or repair site.
    pub fn construction_target(
        &self,
        city: CityId,
        request: c6_sim::state::ConstructionRequest,
    ) -> Option<ProductionItem> {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        economy::construction_target(self.rules(), self.world.state(), city, request).ok()
    }

    /// Every legal site of this wonder in clockwise city-ring order.
    pub fn iter_wonder_plots(
        &self,
        city: CityId,
        kind: c6_core::WonderKind,
    ) -> impl Iterator<Item = PlotId> + '_ {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                economy::wonder_plots(self.rules(), self.world.state(), c, self.player, kind)
            })
    }

    /// One representative legal site per district and wonder.
    pub fn iter_producible_items(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let projects = self
                    .rules()
                    .projects
                    .iter()
                    .map(|p| ProductionItem::Project(p.kind))
                    .filter(move |item| {
                        economy::can_produce(self.rules(), self.world.state(), city, *item).is_ok()
                    });
                self.iter_city_construction(city)
                    .chain(economy::district_sites(
                        self.rules(),
                        self.world.state(),
                        c,
                        self.player,
                    ))
                    .chain(economy::wonder_sites(
                        self.rules(),
                        self.world.state(),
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
        if self.player().kind == c6_sim::state::PlayerKind::Barbarian {
            return None;
        }
        economy::available_upgrade(self.rules(), self.player(), u.kind)
    }

    /// The economic controller evaluates affordability before the command
    /// manager rejects a spent unit. Only return terms for the acting seat.
    pub fn upgrade_terms(&self, unit: UnitId) -> Option<i64> {
        economy::actions::upgrade_terms(self.rules(), self.world.state(), self.actor, unit)
            .ok()
            .map(|plan| plan.gold_cost_hundredths)
    }

    /// Legal replacement and its current treasury debit in hundredths of gold.
    pub fn upgrade_quote(&self, unit: UnitId) -> Option<(c6_core::UnitKind, i64)> {
        let plan =
            economy::actions::prepare_upgrade(self.rules(), self.world.state(), self.actor, unit)
                .ok()?;
        Some((plan.next_kind, plan.gold_cost_hundredths))
    }

    /// Per-turn accumulation after current military demand, before industry.
    pub fn net_military_supply(&self, resource: c6_core::ResourceKind) -> Option<i32> {
        self.rules().resources.get(resource.index())?;
        let gross = *self.strategic_accumulation().get(resource.index())?;
        let demand = self
            .owned_units()
            .filter(|(id, _)| {
                !self
                    .world
                    .state()
                    .unit_grants(*id)
                    .ignore_resource_maintenance
            })
            .map(|(_, u)| self.rules().unit(u.kind))
            .filter(|d| d.prereq_resource == Some(resource))
            .map(|d| i32::from(d.resource_upkeep))
            .sum::<i32>();
        Some(gross - demand)
    }

    pub fn free_city_power(&self, city: CityId) -> Option<i32> {
        let c = self
            .world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(economy::power::free_power(
            self.rules(),
            self.world.state(),
            c,
        ))
    }

    /// XP2 stockpile display and the rates sampled on each player's activation.
    pub fn strategic_balances(&self) -> Vec<economy::stockpile::StrategicBalance> {
        economy::stockpile::balances(self.rules(), self.world.state(), self.player)
    }

    /// Prospective domestic gains on the current map, including grants.
    pub fn strategic_accumulation(&self) -> [i32; 64] {
        economy::stockpile::accumulation(self.rules(), self.world.state(), self.player)
    }

    pub fn aerodrome_capacity(&self, city: CityId) -> Option<(i32, i32)> {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        combat::air::observed_aerodrome_capacity(self.rules(), self.world.state(), city)
    }
    pub fn trained_copies(&self, city: CityId, kind: c6_core::UnitKind) -> Option<i32> {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        self.rules().units.get(kind.index())?;
        Some(c6_sim::economy::trained_copies(
            self.rules(),
            self.world.state(),
            city,
            kind,
        ))
    }
    pub fn unit_maintenance_discount(&self) -> i32 {
        use c6_sim::modifiers::{EvalContext, sum_i32};
        sum_i32(
            self.rules(),
            self.world.state(),
            c6_rules::TargetKind::Player,
            c6_rules::Channel::MaintenanceDiscount,
            &EvalContext::for_player(self.actor),
        )
    }
    pub fn coastal_city(&self, city: CityId) -> bool {
        self.world.state().cities().get(city).is_some_and(|c| {
            c.owner == self.actor && self.world.state().board().is_coastal_land(c.plot)
        })
    }
    /// The observer's share of a visible independent city's accumulated
    /// pressure. XP2 rounds the ratio to Q8 before multiplying by 100.
    pub fn free_city_influence_percent_q8(&self, city: CityId) -> Option<i32> {
        let c = self.world.state().cities().get(city)?;
        if self.player.kind != PlayerKind::Major
            || !self.is_visible(c.plot)
            || self.world.state().players().get(c.owner)?.kind != PlayerKind::FreeCities
        {
            return None;
        }
        let mut ours = 0;
        let mut total = 0;
        for &(player, amount) in &c.identity.accumulated {
            total += amount;
            if player == self.actor {
                ours = amount;
            }
        }
        Some(if total > 0 {
            (ours * 256 / total) as i32 * 100
        } else {
            0
        })
    }

    pub fn current_loyalty_rate_q8(&self, city: CityId) -> Option<i32> {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(diplomacy::loyalty::loyalty_per_turn_q8(self.world, city))
    }

    /// Conversion direction and timer shown at the last city refresh.
    /// A nearby conquest can change the live estimate independently.
    pub fn loyalty_trend(&self, city: CityId) -> Option<diplomacy::loyalty::LoyaltyTrend> {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .map(|c| c.identity.trend)
    }

    /// Estimate from the owner's current aggregate rate. Never expose the
    /// individual foreign sources or advance an unseen opponent.
    pub fn current_loyalty_trend(&self, city: CityId) -> Option<diplomacy::loyalty::LoyaltyTrend> {
        let rate = self.current_loyalty_rate_q8(city)?;
        Some(diplomacy::loyalty::LoyaltyTrend::at_rate(
            self.world.state().cities().get(city)?.loyalty_q8(),
            rate,
        ))
    }

    pub fn can_train_naval(&self, city: CityId) -> bool {
        self.world.state().cities().get(city).is_some_and(|c| {
            c.owner == self.actor && economy::can_train_naval(self.rules(), self.world.state(), c)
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
            .world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
        else {
            return false;
        };
        let Some(d) = self.rules().districts.get(kind.index()) else {
            return false;
        };
        c.territory.contains(&plot)
            && plot != c.plot
            && self.is_visible(plot)
            && self.distance(c.plot, plot) <= economy::CITY_WORK_RADIUS
            && !self.world.state().board().has_structure(plot)
            && !self.world.state().in_park(plot)
            && economy::forecast_district_terrain(
                self.rules(),
                self.world.state(),
                c,
                self.player,
                d,
                plot,
            )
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
            || self.world.state().board().natural_wonder(plot).is_some()
        {
            return None;
        }
        let c = self.world.state().cities().get(city)?;
        let d = self.rules().district(kind);
        if d.cost <= 0
            || !economy::district_limit_allows(self.rules(), self.world.state(), self.player, kind)
            || d.unique && !self.player.unique_districts.contains(kind.index())
            || self
                .rules()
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
            self.rules(),
            self.world.state(),
            c,
            ProductionItem::District { kind, plot },
        ))
    }

    /// Whole production on a building, including suspended work and repair credit.
    pub fn building_progress(&self, city: CityId, kind: c6_core::BuildingKind) -> Option<i32> {
        self.rules().buildings.get(kind.index())?;
        let city = self.own_city(city)?;
        Some(
            (economy::building_progress_q8(self.rules(), self.world.state(), city, kind) >> 8)
                as i32,
        )
    }

    /// XP2's city queue reports whole district production, including repair
    /// credit and suspended investment. Unassigned overflow is separate.
    pub fn district_progress(&self, city: CityId, kind: c6_core::DistrictKind) -> Option<i32> {
        self.rules().districts.get(kind.index())?;
        let city = self.own_city(city)?;
        Some(
            (economy::district_progress_q8(self.rules(), self.world.state(), city, kind) >> 8)
                as i32,
        )
    }

    pub fn district_site_housing(&self, kind: c6_core::DistrictKind, plot: PlotId) -> Option<i32> {
        let d = self.rules().districts.get(kind.index())?;
        if plot.index() >= self.plot_count()
            || !self.is_visible(plot)
            || self.world.state().board().owner(plot) != Some(self.actor)
        {
            return None;
        }
        let bonus = if d.appeal_housing.is_empty() {
            0
        } else {
            let appeal = progression::parks::appeal(self.rules(), self.world.state(), plot);
            d.appeal_housing
                .iter()
                .find(|(minimum, _)| appeal >= *minimum)
                .map_or(0, |(_, n)| *n)
        };
        Some(d.housing + bonus)
    }

    pub fn owned_identity_pressure_q8(&self, city: CityId) -> Option<i32> {
        Some(diplomacy::loyalty::identity_pressure_q8(
            self.rules(),
            self.world.state(),
            self.own_city(city)?,
        ))
    }

    /// Completed and in-progress wonders. A repair can leave additional
    /// internal districts but the city owns only one instance per type.
    pub fn own_wonder_count(&self, city: CityId) -> usize {
        let Some(c) = self.own_city(city) else {
            return 0;
        };
        c.territory
            .iter()
            .filter(|&&p| {
                self.world
                    .state()
                    .board()
                    .wonder(p)
                    .is_some_and(|k| self.world.state().wonder_city(k) == Some(city))
                    || self
                        .world
                        .state()
                        .board()
                        .wonder_site(p)
                        .is_some_and(|site| {
                            site.city == city && !self.world.state().wonder_ever_built(site.kind)
                        })
            })
            .count()
    }

    pub fn owns_wonder_in(&self, city: CityId) -> bool {
        self.world.state().cities().get(city).is_some_and(|c| {
            c.owner == self.actor
                && c.territory.iter().any(|&plot| {
                    self.world
                        .state()
                        .board()
                        .wonder(plot)
                        .is_some_and(|kind| self.world.state().wonder_city(kind) == Some(city))
                })
        })
    }

    pub fn own_city_threat_profile(&self, city: CityId) -> Option<(i32, i32)> {
        self.own_city(city)?;
        combat::city_threat_profile(self.world, city)
    }

    pub fn own_city_defense(&self, city: CityId) -> Option<i32> {
        self.own_city_defense_profile(city)
            .map(|(defense, _)| defense)
    }

    /// Includes suspended sites and pillaged districts owned by this seat.
    pub fn own_district_at(&self, plot: PlotId) -> Option<c6_sim::state::District> {
        if plot.index() >= self.plot_count() {
            return None;
        }
        self.own_district(self.world.state().board().district(plot)?)
    }

    pub fn own_district(&self, id: c6_core::DistrictId) -> Option<c6_sim::state::District> {
        let d = self.world.state().district_snapshot(id)?;
        self.world
            .state()
            .cities()
            .get(d.city)
            .filter(|c| c.owner == self.actor)?;
        Some(d)
    }

    /// Current district output before contributions from its buildings.
    pub fn own_district_yields(&self, id: c6_core::DistrictId) -> Option<Yields> {
        let d = self.own_district(id)?;
        if d.completed
            && !d.pillaged
            && (!self.is_visible(d.plot)
                || self.world.state().board().owner(d.plot) != Some(self.actor))
        {
            return None;
        }
        economy::district_output(self.rules(), self.world.state(), id)
    }

    fn production_city(&self, city: CityId, item: ProductionItem) -> Option<&'a City> {
        let c = self
            .world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        use ProductionItem::*;
        let valid = match item {
            District { kind, plot } => {
                kind.index() < self.rules().districts.len() && c.territory.contains(&plot)
            }
            Wonder { kind, plot } => {
                kind.index() < self.rules().wonders.len() && c.territory.contains(&plot)
            }
            Unit(k) | Formation { kind: k, .. } => k.index() < self.rules().units.len(),
            Building(k) | RepairBuilding(k) => k.index() < self.rules().buildings.len(),
            Project(k) => k.index() < self.rules().projects.len(),
            RepairDistrict(id) => c.districts.contains(&id),
        };
        valid.then_some(c)
    }

    /// Permanent type restrictions for this seat, before research, city and stock checks.
    pub fn trainable_unit_type(&self, kind: c6_core::UnitKind) -> bool {
        economy::trainable_unit_type(self.rules(), self.player, kind)
    }

    /// Era used by promotion-class training policies, including start-era fallback.
    pub fn unit_training_era(&self, kind: c6_core::UnitKind) -> c6_rules::Era {
        self.rules()
            .unit(kind)
            .training_era(self.world.state().start_era())
    }

    /// Check the unit type and naval access for a combat production forecast.
    /// Does not authorize an order. Live training still requires all prerequisites.
    pub fn potential_combat_unit(&self, city: CityId, kind: c6_core::UnitKind) -> bool {
        self.own_city(city).is_some()
            && self.trainable_unit_type(kind)
            && self.rules().unit(kind).is_combat()
            && (self.rules().unit(kind).domain != c6_rules::Domain::Sea
                || self.can_train_naval(city))
    }

    /// Read research rates and recurring outputs in one budget pass,
    /// preserving the order of owned cities.
    pub fn research_and_production(&self) -> (Yields, Vec<ProductionForecast<'_>>) {
        let (rates, cities) = self.income_and_production();
        (rates.research(), cities)
    }

    /// Gross Q8 rates before paying upkeep, with the same city forecasts.
    pub fn income_and_production(&self) -> (economy::IncomeQ8, Vec<ProductionForecast<'_>>) {
        let mut cities = Vec::with_capacity(self.player.cities.len());
        let rates = economy::treasury::income_with_production(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
            |id, yields, net_amenities, production_q8| {
                if let Some(city) = self.own_city(id) {
                    cities.push(ProductionForecast {
                        view: self,
                        city,
                        yields,
                        net_amenities,
                        production_q8,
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
        economy::forecast_turns(self.rules(), self.world.state(), c, item, 0)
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
        economy::forecast_turns(self.rules(), self.world.state(), c, item, percent)
    }

    /// Cost in hundredths of production for an item that can start now.
    pub fn production_cost(&self, city: CityId, item: ProductionItem) -> Option<i32> {
        let c = self.production_city(city, item)?;
        economy::can_produce(self.rules(), self.world.state(), city, item).ok()?;
        Some(economy::city_production_cost_hundredths(
            self.rules(),
            self.world.state(),
            c,
            item,
        ))
    }

    pub fn district_site_yields(
        &self,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<Yields> {
        if kind.index() >= self.rules().districts.len()
            || plot.index() >= self.plot_count()
            || !self.is_visible(plot)
            || self.world.state().board().owner(plot) != Some(self.actor)
        {
            return None;
        }
        Some(economy::district_adjacency_yields(
            self.rules(),
            self.world.state(),
            kind,
            plot,
        ))
    }

    /// Net changes to neighboring improvements, including thresholds
    /// such as one yield for every two adjacent districts.
    pub fn district_neighbor_change(
        &self,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<Yields> {
        self.rules().districts.get(kind.index())?;
        if plot.index() >= self.plot_count()
            || !self.is_visible(plot)
            || self.world.state().board().owner(plot) != Some(self.actor)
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
            let d = self.rules().improvement(m.improvement);
            delta += economy::improvement_adjacency_with_site(
                self.rules(),
                self.world.state(),
                n,
                d,
                Some((plot, kind)),
            ) - economy::improvement_adjacency(self.rules(), self.world.state(), n, d);
        }
        Some(delta)
    }

    /// Live Tourism lens for owned plots, independent of the last distribution.
    pub fn tourism_at(&self, plot: PlotId) -> Option<i32> {
        if plot.index() >= self.world.state().board().geometry().plot_count()
            || self.world.state().board().owner(plot) != Some(self.actor)
        {
            return None;
        }
        Some(progression::culture::tourism_at(
            self.rules(),
            self.world.state(),
            plot,
        ))
    }

    /// The owner's accumulated credits remain available after a site changes hands.
    pub fn lifetime_tourism_at(&self, plot: PlotId) -> i32 {
        self.player
            .tourism
            .locations
            .iter()
            .find(|row| row.plot == plot)
            .map_or(0, |row| row.lifetime)
    }

    pub fn city_tourism(&self, city: CityId) -> Option<i32> {
        self.own_city(city)?;
        progression::culture::city_tourism_per_turn(self.rules(), self.world.state(), city)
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
                .rules()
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
        let board = self.world.state().board();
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
                    ctx.plot.id = Some(p);
                    predicate.is_none_or(|test| {
                        modifiers::predicate_matches(self.rules(), self.world.state(), &ctx, test)
                    })
                })
                .count() as i32,
        )
    }

    /// Project the building's own yield, prior to specialist reassignment.
    pub fn building_output(&self, city: CityId, kind: c6_core::BuildingKind) -> Option<Yields> {
        self.own_city(city)?;
        economy::building_output(self.rules(), self.world.state(), city, kind)
    }

    pub fn iter_city_projects(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.rules()
            .projects
            .iter()
            .map(|p| ProductionItem::Project(p.kind))
            .filter(move |item| self.production_cost(city, *item).is_some())
    }

    pub fn city_radius(&self, city: CityId) -> impl Iterator<Item = PlotId> + '_ {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| self.world.state().board().geometry().city_plots(c.plot))
    }

    pub fn has_great_people_available(&self) -> bool {
        c6_rules::GreatPersonClass::TIMELINE
            .into_iter()
            .any(|k| self.world.state().great_people().offer(k).is_some())
    }

    pub fn game_progress_percent(&self) -> i32 {
        let tech = self.player.techs.count() as usize * 100 / self.rules().techs.len().max(1);
        let civic = self.player.civics.count() as usize * 100 / self.rules().civics.len().max(1);
        tech.max(civic).min(100) as i32
    }
}

impl PlayerView<'_> {
    /// Tourism generated by works held by this city, including theming.
    pub fn work_tourism(&self, city: CityId) -> Option<i32> {
        let city = self.own_city(city)?;
        Some(progression::works::owner_output(self.rules(), self.world.state(), city).1)
    }
}
