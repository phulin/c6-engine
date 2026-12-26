//! Construction choices, formation orders and Faith costs.
use super::*;
impl<'a> PlayerView<'a> {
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

    pub fn can_train_naval(&self, city: CityId) -> bool {
        self.state.cities().get(city).is_some_and(|c| {
            c.owner == self.actor && economy::can_train_naval(self.rules, self.state, c)
        })
    }

    /// Terrain, occupancy and working-city checks without the district's
    /// tech, civic or population requirements.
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
            && economy::valid_district_terrain(self.rules, self.state, c, self.player, d, plot)
                .is_ok()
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

    pub fn own_district(&self, id: c6_core::DistrictId) -> Option<&'a c6_state::District> {
        let d = self.state.districts().get(id)?;
        self.state
            .cities()
            .get(d.city)
            .filter(|c| c.owner == self.actor)?;
        Some(d)
    }

    /// Cost in hundredths of production for an item that can start now.
    pub fn production_cost(&self, city: CityId, item: ProductionItem) -> Option<i32> {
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
        if !valid {
            return None;
        }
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
