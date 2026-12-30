use super::*;
use crate::state::great_people::{Offer, Past, RecruitmentMoment};
use c6_core::{DistrictId, PlayerId};
use c6_rules::GreatPersonClass;
impl WorldMut<'_> {
    pub fn set_great_person_offers(&mut self, offers: [Option<Offer>; GreatPersonClass::COUNT]) {
        let g = &mut self.state.great_people;
        g.current = offers;
        g.initialized = true;
    }
    pub fn set_great_person_offer(&mut self, class: GreatPersonClass, offer: Option<Offer>) {
        self.state.great_people.current[class as usize] = offer;
    }
    pub fn set_great_person_individual(
        &mut self,
        class: GreatPersonClass,
        person: c6_rules::great_people::IndividualId,
    ) {
        self.state.great_people.current[class as usize]
            .as_mut()
            .expect("live offer")
            .person = person;
    }
    pub fn claim_great_person_offer(&mut self, class: GreatPersonClass, player: PlayerId) {
        self.state.great_people.current[class as usize]
            .as_mut()
            .expect("live offer")
            .claimant = Some(player);
    }
    pub fn record_great_person_past(&mut self, past: Past) {
        self.state.great_people.past.push(past);
        if let Some((owner, id)) = past.recipient
            && self.units().get(id).is_some_and(|u| u.owner == owner)
            && let Some(active) = self.state.active_commanders()
        {
            active.add(past);
        }
    }
    pub fn record_created_work(&mut self, id: c6_rules::works::WorkId) {
        self.state.great_people.created.push(id);
    }
    pub fn record_recruitment_moment(&mut self, player: PlayerId, moment: RecruitmentMoment) {
        self.state.great_people.moments.push((player, moment));
    }
    pub fn add_adjacency_tourism(&mut self, districts: impl IntoIterator<Item = DistrictId>) {
        self.state.great_people.adjacency_tourism.extend(districts);
    }
    pub fn grant_extra_air_slot(&mut self, district: Option<DistrictId>) {
        self.state.great_people.extra_air_slot = district;
    }
    pub fn grant_holy_science(&mut self, district: DistrictId) {
        let old = self.state.great_people.holy_science.replace(district);
        for site in old.into_iter().chain([district]) {
            if let Some(d) = self.state.districts.get(site) {
                self.state.power_changed(d.city);
            }
        }
    }
    pub fn remove_district_grants(&mut self, id: DistrictId) {
        let g = &mut self.state.great_people;
        g.adjacency_tourism.retain(|&site| site != id);
        if g.holy_science == Some(id) {
            g.holy_science = None;
        }
        if g.extra_air_slot == Some(id) {
            g.extra_air_slot = None;
        }
        if let Some(d) = self.state.districts.get(id) {
            self.state.power_changed(d.city);
        }
    }
}
