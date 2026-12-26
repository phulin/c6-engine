//! Congress rights and announced results. Individual ballots stay private.
use super::PlayerView;
use c6_state::congress::{Emergency, EmergencyKey, Stage};

impl<'a> PlayerView<'a> {
    pub fn emergency_proposals(&self) -> impl Iterator<Item = EmergencyKey> + '_ {
        c6_sim::diplomacy::congress::emergency::proposals(self.state, self.actor)
    }

    pub fn emergencies(&self) -> impl Iterator<Item = &'a Emergency> + '_ {
        self.state
            .congress()
            .emergencies
            .iter()
            .filter(|e| e.stage != Stage::Proposed && e.voting_eligible(self.actor))
    }
    pub fn congress_targets(
        &self,
        issue: c6_state::congress::Issue,
    ) -> Vec<c6_state::congress::Target> {
        c6_sim::diplomacy::congress::choices(self.rules, self.state, self.actor, issue)
    }

    pub fn competitions(&self) -> impl Iterator<Item = &'a c6_state::congress::Competition> + '_ {
        self.state
            .congress()
            .competitions
            .iter()
            .filter(|c| c.stage != c6_state::congress::Stage::Proposed)
    }
    pub fn congress_resolutions(&self) -> &'a [c6_state::congress::Resolution] {
        &self.state.congress().resolutions
    }

    pub fn next_congress(&self) -> Option<u32> {
        let turn = self.state.congress().next_session;
        (turn > 0).then_some(turn)
    }
}
