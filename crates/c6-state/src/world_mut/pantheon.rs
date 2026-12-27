use super::{Delta, WorldMut};
use c6_core::{BeliefId, PlayerId};

impl WorldMut<'_> {
    pub fn set_pantheon_founder(&mut self, next: Option<PlayerId>) {
        let previous = self.state.pantheon_founder;
        if previous != next {
            self.state.pantheon_founder = next;
            for player in previous.into_iter().chain(next) {
                self.deltas.push(Delta::ReligionChanged { player });
            }
        }
    }

    pub fn claim_pantheon(&mut self, player: PlayerId, belief: BeliefId) {
        self.state.pantheons_claimed.insert(belief.index());
        if let Some(p) = self.state.players.get_mut(player) {
            p.pantheon = Some(belief);
            self.deltas.push(Delta::ReligionChanged { player });
        }
    }
}
