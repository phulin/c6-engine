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
    pub(crate) fn reject_great_person(
        &mut self,
        class: GreatPersonClass,
        player: PlayerId,
        fee: i32,
    ) -> Offer {
        let g = &mut self.state.great_people;
        let offer = g.current[class as usize].as_mut().unwrap();
        offer.claimant = None;
        g.rejections.push((offer.person, player));
        self.change_person_points(player, class, -100 * fee);
        let offer = self.state.great_people.current[class as usize]
            .as_mut()
            .unwrap();
        offer.cost = (offer.cost - fee).max(0);
        *offer
    }

    pub fn set_great_person_offer(&mut self, class: GreatPersonClass, next: Option<Offer>) {
        let g = &mut self.state.great_people;
        let Some(old) = std::mem::replace(&mut g.current[class as usize], next) else {
            return;
        };
        // XP2 calls remove_if without erasing the tail. Later eligibility
        // checks still see those entries, keyed by individual and player.
        let mut dst = 0;
        for src in 0..g.rejections.len() {
            if g.rejections[src].0 != old.person {
                g.rejections[dst] = g.rejections[src];
                dst += 1;
            }
        }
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
        {
            self.state.active_commanders().add(past);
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
                self.state.district_income(d.city);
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
            self.state.district_income(d.city);
        }
    }
}
