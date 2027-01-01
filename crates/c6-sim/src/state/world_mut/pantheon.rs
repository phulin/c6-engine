use super::WorldMut;
use c6_core::{BeliefId, PlayerId};
use c6_rules::modifier::CityChange;

impl WorldMut<'_> {
    pub fn set_pantheon_founder(&mut self, next: Option<PlayerId>) {
        let previous = self.state.pantheon_founder;
        if previous != next {
            self.state.pantheon_founder = next;
        }
    }

    pub fn claim_pantheon(&mut self, player: PlayerId, belief: BeliefId) {
        self.state.pantheons_claimed.insert(belief.index());
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.pantheon = Some(belief);
        }
        self.empire_effects_changed(player, CityChange::Religion);
        let cities = self.state.players.get(player).unwrap().cities.clone();
        self.state.owned_yields(&cities);
        self.state.player_trade(player);
    }
}
