//! Congress rights and announced results. Ballots stay private until adjudication.
use super::PlayerView;
use c6_sim::state::congress::Emergency;

impl<'a> PlayerView<'a> {
    pub fn emergencies(&self) -> impl Iterator<Item = &'a Emergency> + '_ {
        self.world
            .state()
            .congress()
            .emergencies
            .iter()
            .filter(|e| {
                e.stage.current(e.start, e.end, self.world.state().turn())
                    && e.voting_eligible(self.actor)
            })
    }
    pub fn congress_targets(
        &self,
        issue: c6_sim::state::congress::Issue,
    ) -> Vec<c6_sim::state::congress::Target> {
        c6_sim::diplomacy::congress::choices(self.rules(), self.world.state(), self.actor, issue)
    }

    pub fn competitions(
        &self,
    ) -> impl Iterator<Item = &'a c6_sim::state::congress::Competition> + '_ {
        self.world
            .state()
            .congress()
            .competitions
            .iter()
            .filter(|c| c.stage.current(c.start, c.end, self.world.state().turn()))
    }
    pub fn congress_resolutions(&self) -> &'a [c6_sim::state::congress::Resolution] {
        // GetActiveResolutions is empty throughout either voting segment.
        // Outgoing modifiers still operate until normal adjudication.
        let congress = self.world.state().congress();
        if congress.agenda.is_empty() {
            &congress.resolutions
        } else {
            &[]
        }
    }
}
