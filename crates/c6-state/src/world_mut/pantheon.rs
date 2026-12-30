use super::WorldMut;
use c6_core::{BeliefId, PlayerId};

impl<S: crate::WorldSystems> WorldMut<'_, S> {
    pub fn set_pantheon_founder(&mut self, next: Option<PlayerId>) {
        let previous = self.state.pantheon_founder;
        if previous != next {
            self.state.pantheon_founder = next;
            self.systems.invalidate_navigation();
        }
    }

    pub fn claim_pantheon(&mut self, player: PlayerId, belief: BeliefId) {
        self.state.pantheons_claimed.insert(belief.index());
        if let Some(p) = self.state.players.get_mut(player) {
            p.pantheon = Some(belief);
            self.systems.invalidate_navigation();
        }
    }
}
