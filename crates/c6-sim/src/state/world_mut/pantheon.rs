use super::WorldMut;
use c6_core::{BeliefId, PlayerId};

impl WorldMut<'_> {
    pub fn set_pantheon_founder(&mut self, next: Option<PlayerId>) {
        let previous = self.state.pantheon_founder;
        if previous != next {
            self.state.pantheon_founder = next;
        }
    }

    pub fn claim_pantheon(&mut self, player: PlayerId, belief: BeliefId) {
        self.operation(|this| {
            this.state.changed(super::Change::Player(player));
            this.state.pantheons_claimed.insert(belief.index());
            if let Some(p) = this.state.players.get_mut(player) {
                p.facts.pantheon = Some(belief);
            }
        })
    }
}
