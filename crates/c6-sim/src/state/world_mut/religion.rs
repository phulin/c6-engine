use super::*;
use c6_core::{BeliefId, ReligionId};
use c6_rules::BeliefKind;
use c6_rules::modifier::CityChange;
impl WorldMut<'_> {
    pub fn set_religion_belief(
        &mut self,
        id: ReligionId,
        kind: BeliefKind,
        belief: Option<BeliefId>,
    ) {
        let Some(religion) = self.state.religions.get_mut(id) else {
            return;
        };
        match kind {
            BeliefKind::Founder => religion.founder_belief = belief.unwrap_or(BeliefId::NONE),
            BeliefKind::Follower => religion.follower_belief = belief.unwrap_or(BeliefId::NONE),
            BeliefKind::Worship => religion.worship = belief,
            BeliefKind::Enhancer => religion.enhancer = belief,
            BeliefKind::Pantheon => return,
        }
        if let Some(player) = self.state.players.get_mut(religion.founder) {
            religion.update_order(&mut player.religion_progress.belief_order);
        }
        let founder = religion.founder;
        self.empire_effects_changed(founder, CityChange::Religion);
        // Religious Convert also inherits the majority faith's unit enhancers.
        if kind == BeliefKind::Enhancer {
            self.refresh_shared_belief(id);
        }
        if kind == BeliefKind::Founder {
            self.state.envoy_thresholds(founder);
            self.refresh_shared_belief(id);
        } else {
            let cities: Vec<_> = self
                .state
                .cities
                .iter()
                .filter(|(_, c)| c.majority_religion() == Some(id))
                .map(|(id, _)| id)
                .collect();
            for city in cities {
                self.state
                    .city_effects_changed(&[city], CityChange::Religion);
                self.state.reprice_structures(city);
                self.state.refresh_route_total(city);
            }
        }
    }
}

impl WorldMut<'_> {
    fn refresh_shared_belief(&mut self, faith: ReligionId) {
        let owners: Vec<_> = self
            .state
            .players
            .iter()
            .filter_map(|(id, p)| {
                (p.leader == Some(c6_rules::Leader::Mvemba)
                    && crate::progression::religion::benefits::founder_faith(self.state, p)
                        == Some(faith))
                .then_some(id)
            })
            .collect();
        for owner in owners {
            self.empire_effects_changed(owner, CityChange::Religion);
            self.state.envoy_thresholds(owner);
        }
    }

    // Only a majority change attaches different beliefs. Chinguetti also
    // counts individual followers, even if the same religion stays ahead.
    pub(super) fn pressure_changed(&mut self, id: CityId, before: Option<ReligionId>) {
        if self.state.cities.get(id).unwrap().majority_religion() != before {
            self.recheck_religious_sites();
        }
        self.refresh_city_faith(id, before);
    }

    pub(crate) fn recheck_religious_sites(&mut self) {
        self.state.placements.religious_sites.clear();
    }

    pub(super) fn refresh_city_faith(&mut self, id: CityId, before: Option<ReligionId>) {
        let c = self.state.cities.get(id).unwrap();
        let owner = c.owner;
        let after = c.majority_religion();
        let changed = before != after;
        if changed
            && self
                .state
                .players
                .get(owner)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
        {
            for faith in before.into_iter().chain(after) {
                if let Some(r) = self.state.religions.get(faith)
                    && r.founder_belief == BeliefId::PapalPrimacy
                {
                    self.state.envoy_thresholds(r.founder);
                    self.refresh_shared_belief(faith);
                }
            }
        }
        if changed {
            if self
                .state
                .players
                .get(owner)
                .is_some_and(|p| p.leader == Some(c6_rules::Leader::Mvemba))
            {
                self.empire_effects_changed(owner, CityChange::Religion);
                self.state.envoy_thresholds(owner);
            }
            self.state.city_effects_changed(&[id], CityChange::Religion);
            self.state.reprice_structures(id);
            self.state.refresh_route_total(id);
        } else if self.state.players.get(owner).is_some_and(|p| {
            matches!(
                p.leader,
                Some(c6_rules::Leader::Gandhi | c6_rules::Leader::Chandragupta)
            )
        }) {
            // Dharma counts minority faiths even if the majority did not change.
            self.state.city_effects_changed(&[id], CityChange::Religion);
            self.state.reprice_structures(id);
        } else {
            self.state.touch_city(id);
        }
        if self
            .state
            .has_city_state_bonus(owner, c6_rules::CityState::Chinguetti)
        {
            let p = self.state.players.get(owner).unwrap();
            if changed && p.religion.is_none() {
                for city in p.cities.clone() {
                    if city != id {
                        self.state.refresh_route_total(city);
                    }
                }
            } else if !changed && self.state.routes_at(id).any(|r| r.origin == id) {
                // Only outgoing routes pay for Chinguetti followers. The
                // relevant religion can change outside this city.
                self.state.refresh_route_total(id);
            }
        }
    }

    pub(super) fn population_changed(
        &mut self,
        id: CityId,
        old_population: u16,
        before: Option<ReligionId>,
    ) {
        self.state.update_loyalty_pressure(id);
        let city = self.state.cities.get(id).unwrap();
        if city.majority_religion() != before {
            self.pressure_changed(id, before);
        } else if crate::modifiers::building_tier_changed(old_population, city.population) {
            self.state.district_income(id);
        } else {
            self.state.local_income(id);
        }
        self.state.refresh_city_trade(id);
    }

    pub(crate) fn apply_founding_pressure(&mut self, id: CityId, faith: ReligionId) {
        let city = self.state.cities.get_mut(id).unwrap();
        let before = city.majority_religion();
        city.apply_founding_pressure(faith);
        self.pressure_changed(id, before);
    }
    pub fn remove_city_pressure_q8(&mut self, id: CityId, faith: ReligionId, amount: i32) {
        let city = self.state.cities.get_mut(id).unwrap();
        let before = city.majority_religion();
        city.remove_pressure_q8(faith, amount);
        self.pressure_changed(id, before);
    }
    pub(crate) fn spread_city_religion(
        &mut self,
        id: CityId,
        faith: ReligionId,
        remove: i32,
        strength: i32,
    ) {
        let city = self.state.cities.get_mut(id).unwrap();
        let before = city.majority_religion();
        city.remove_other_religions(faith, remove);
        city.add_pressure_q8(faith, strength);
        self.pressure_changed(id, before);
    }
}
