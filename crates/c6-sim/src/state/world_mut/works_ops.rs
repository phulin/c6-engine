use super::*;
use crate::state::works::{Slot, Venue, Work};
impl WorldMut<'_> {
    pub fn insert_work(&mut self, work: Work) {
        let city = work.slot.city;
        if let Some(c) = self.state.cities.get_mut(city) {
            c.works.push(work);
        }
        self.record_work_identity(work);
        self.state.refresh_city(city);
    }

    pub fn replace_work(&mut self, slot: Slot, work: Work) {
        let city = slot.city;
        if let Some(c) = self.state.cities.get_mut(city) {
            c.works.retain(|w| w.slot != slot);
            c.works.push(work);
        }
        self.record_work_identity(work);
        self.state.refresh_city(city);
    }

    pub fn remove_work(&mut self, slot: Slot) -> Option<Work> {
        let c = self.state.cities.get_mut(slot.city)?;
        let index = c.works.iter().position(|work| work.slot == slot)?;
        let work = c.works.remove(index);
        self.state.refresh_city(slot.city);
        Some(work)
    }

    pub fn remove_works_in_venue(&mut self, city: CityId, venue: Venue) -> Vec<Work> {
        let Some(c) = self.state.cities.get_mut(city) else {
            return Vec::new();
        };
        let mut removed = Vec::new();
        c.works.retain(|work| {
            if work.slot.venue == venue {
                removed.push(*work);
                false
            } else {
                true
            }
        });
        self.state.refresh_city(city);
        removed
    }

    pub fn remove_works_except_venue(&mut self, city: CityId, venue: Venue) -> Vec<Work> {
        let Some(c) = self.state.cities.get_mut(city) else {
            return Vec::new();
        };
        let mut removed = Vec::new();
        c.works.retain(|work| {
            if work.slot.venue != venue {
                removed.push(*work);
                false
            } else {
                true
            }
        });
        self.state.refresh_city(city);
        removed
    }

    pub fn clear_works(&mut self, city: CityId) {
        if let Some(c) = self.state.cities.get_mut(city) {
            c.works.clear();
        }
        self.state.refresh_city(city);
    }

    pub fn reverse_works(&mut self, city: CityId) {
        if let Some(c) = self.state.cities.get_mut(city) {
            c.works.reverse();
        }
        self.state.refresh_city(city);
    }

    pub fn set_artifact_kind(&mut self, slot: Slot, kind: u8) {
        if let Some(work) = self
            .state
            .cities
            .get_mut(slot.city)
            .and_then(|c| c.works.iter_mut().find(|w| w.slot == slot))
            && let Some(artifact) = &mut work.artifact
        {
            artifact.kind = kind;
        }
        self.state.refresh_city(slot.city);
    }

    pub fn set_artifact_era(&mut self, slot: Slot, era: c6_rules::Era) {
        if let Some(work) = self
            .state
            .cities
            .get_mut(slot.city)
            .and_then(|c| c.works.iter_mut().find(|w| w.slot == slot))
            && let Some(artifact) = &mut work.artifact
        {
            artifact.site.era = era;
        }
        self.state.refresh_city(slot.city);
    }

    pub fn set_artifact_origin(&mut self, slot: Slot, origin: PlayerId) {
        if let Some(work) = self
            .state
            .cities
            .get_mut(slot.city)
            .and_then(|c| c.works.iter_mut().find(|w| w.slot == slot))
            && let Some(artifact) = &mut work.artifact
        {
            artifact.origin = origin;
        }
        self.state.refresh_city(slot.city);
    }

    pub fn set_work_order(&mut self, city: CityId, order: &[Slot]) {
        let Some(c) = self.state.cities.get_mut(city) else {
            return;
        };
        c.works.sort_by_key(|work| {
            order
                .iter()
                .position(|slot| *slot == work.slot)
                .unwrap_or(usize::MAX)
        });
        self.state.refresh_city(city);
    }

    pub fn set_artifact_kind_at(&mut self, city: CityId, index: usize, kind: u8) {
        if let Some(artifact) = self
            .state
            .cities
            .get_mut(city)
            .and_then(|c| c.works.get_mut(index))
            .and_then(|w| w.artifact.as_mut())
        {
            artifact.kind = kind;
        }
        self.state.refresh_city(city);
    }
    pub fn set_artifact_era_at(&mut self, city: CityId, index: usize, era: c6_rules::Era) {
        if let Some(artifact) = self
            .state
            .cities
            .get_mut(city)
            .and_then(|c| c.works.get_mut(index))
            .and_then(|w| w.artifact.as_mut())
        {
            artifact.site.era = era;
        }
        self.state.refresh_city(city);
    }
    pub fn set_artifact_origin_at(&mut self, city: CityId, index: usize, origin: PlayerId) {
        if let Some(artifact) = self
            .state
            .cities
            .get_mut(city)
            .and_then(|c| c.works.get_mut(index))
            .and_then(|w| w.artifact.as_mut())
        {
            artifact.origin = origin;
        }
        self.state.refresh_city(city);
    }

    fn record_work_identity(&mut self, work: Work) {
        if let c6_rules::WorkKind::Product(kind, index) = work.kind {
            self.state.created_products[kind as usize] |= 1 << index;
        }
        if let Some(relic) = work.relic {
            self.state.created_relics.insert(relic as usize);
        }
    }
}
