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
