use super::*;
use c6_core::{BeliefId, ReligionId};
use c6_rules::BeliefKind;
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
        self.refresh_player_effects(founder);
        if kind != BeliefKind::Founder {
            let cities: Vec<_> = self
                .state
                .cities
                .iter()
                .filter(|(_, c)| c.owner != founder && c.majority_religion() == Some(id))
                .map(|(id, _)| id)
                .collect();
            for city in cities {
                self.state.refresh_city(city);
            }
        }
    }
}

impl WorldMut<'_> {
    pub(crate) fn apply_founding_pressure(&mut self, id: CityId, faith: ReligionId) {
        self.state
            .cities
            .get_mut(id)
            .unwrap()
            .apply_founding_pressure(faith);
        self.state.refresh_city(id);
    }
    pub fn remove_city_pressure_q8(&mut self, id: CityId, faith: ReligionId, amount: i32) {
        self.state
            .cities
            .get_mut(id)
            .unwrap()
            .remove_pressure_q8(faith, amount);
        self.state.refresh_city(id);
    }
    pub(crate) fn spread_city_religion(
        &mut self,
        id: CityId,
        faith: ReligionId,
        remove: i32,
        strength: i32,
    ) {
        let city = self.state.cities.get_mut(id).unwrap();
        city.remove_other_religions(faith, remove);
        city.add_pressure_q8(faith, strength);
        self.state.refresh_city(id);
    }
}
