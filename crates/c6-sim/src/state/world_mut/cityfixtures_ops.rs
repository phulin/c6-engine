use super::*;
use crate::state::ProductionOrder;

impl WorldMut<'_> {
    pub fn append_city_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue.push(order);
        }
        self.state.touch_city(id);
    }

    pub fn set_city_production_overflow_stored(&mut self, id: CityId, stored: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.production_overflow = stored;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_building_locations(
        &mut self,
        id: CityId,
        locations: Vec<(c6_core::BuildingKind, PlotId)>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.building_plots = locations;
        }
        self.state.refresh_city(id);
    }

    pub fn set_city_works(&mut self, id: CityId, works: Vec<crate::state::works::Work>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.works = works;
        }
        self.state.refresh_city(id);
    }

    pub fn set_city_worker_plots(&mut self, id: CityId, plots: Vec<PlotId>) {
        self.set_city_worked_plots(id, plots);
    }

    pub fn clear_city_faiths(&mut self, id: CityId) {
        self.set_city_faiths(id, Vec::new());
    }
}

impl WorldMut<'_> {
    pub fn damage_city_hp(&mut self, id: CityId, amount: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.hp = city.hp.saturating_sub(amount);
        }
        self.state.touch_city(id);
    }

    pub fn add_city_building_locations(
        &mut self,
        id: CityId,
        locations: impl IntoIterator<Item = (c6_core::BuildingKind, PlotId)>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.building_plots.extend(locations);
        }
        self.state.refresh_city(id);
    }

    pub fn add_city_works(
        &mut self,
        id: CityId,
        works: impl IntoIterator<Item = crate::state::works::Work>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.works.extend(works);
        }
        self.state.refresh_city(id);
    }

    pub fn set_city_pillaged_building(
        &mut self,
        id: CityId,
        kind: c6_core::BuildingKind,
        pillaged: bool,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            if pillaged {
                city.pillaged_buildings.insert(kind.index());
            } else {
                city.pillaged_buildings.remove(kind.index());
            }
        }
        self.state.refresh_city(id);
    }
}

impl WorldMut<'_> {
    pub fn initiate_city_majority(&mut self, id: CityId) -> Option<ReligionId> {
        let result = self
            .state
            .cities
            .get_mut(id)
            .and_then(|city| city.initiate_majority());
        self.state.refresh_city(id);
        result
    }
}

impl WorldMut<'_> {
    pub fn add_city_identity_accumulated(&mut self, id: CityId, player: PlayerId, amount: i64) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity.accumulated.push((player, amount));
        }
        self.state.refresh_city(id);
    }
}

impl WorldMut<'_> {
    pub fn add_city_work(&mut self, id: CityId, work: crate::state::works::Work) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.works.push(work);
        }
        self.state.refresh_city(id);
    }

    pub fn append_city_suspended_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.suspended.push(order);
        }
        self.state.touch_city(id);
    }
}

impl WorldMut<'_> {
    pub fn set_city_inherited_urban_defenses(&mut self, id: CityId, amount: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity.inherited_urban_defenses = amount;
        }
        self.state.refresh_city(id);
    }
}
