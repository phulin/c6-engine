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
    pub fn observed_owner_kind(&self, unit: UnitId) -> Option<PlayerKind> {
        let observed = self.iter_visible_foreign_units().find(|u| u.id == unit)?;
        self.state.players().get(observed.owner).map(|p| p.kind)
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
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(combat::evaluate_city_defense(
            self.rules,
            self.state,
            self.runtime,
            city,
        ))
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
        if let ProductionItem::District { kind, plot } = item
            && (kind.index() >= self.rules.districts.len() || !c.territory.contains(&plot))
        {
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
