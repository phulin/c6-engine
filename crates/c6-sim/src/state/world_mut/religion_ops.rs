use super::*;
use c6_core::{BeliefId, PlayerId, ReligionId};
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
        for i in 0..self.state.players.slot_count() {
            self.refresh_player_effects(PlayerId::from_index(i));
        }
    }
}
