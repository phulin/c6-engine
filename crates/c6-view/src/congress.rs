//! Congress rights and announced results. Individual ballots stay private.
use super::PlayerView;
use c6_state::congress::{Emergency, EmergencyKey, Issue, Resolution, Vote};

impl<'a> PlayerView<'a> {
    pub fn emergency_proposals(&self) -> impl Iterator<Item = EmergencyKey> + '_ {
        c6_sim::diplomacy::congress::emergency::proposals(self.state, self.actor)
    }

    pub fn emergencies(&self) -> impl Iterator<Item = &'a Emergency> + '_ {
        self.state.congress().emergencies.iter().filter(|e| {
            e.stage.current(e.start, e.end, self.state.turn()) && e.voting_eligible(self.actor)
        })
    }
    pub fn congress_targets(
        &self,
        issue: c6_state::congress::Issue,
    ) -> Vec<c6_state::congress::Target> {
        c6_sim::diplomacy::congress::choices(self.rules, self.state, self.actor, issue)
    }

    /// All affordable ballots for a pending issue, including the free
    /// first vote. Each submission changes the budget for later issues.
    pub fn iter_congress_votes(&self, issue: Issue) -> impl Iterator<Item = Vote> + '_ {
        let favor = self.player.diplomatic_favor;
        let speed = self.state.game_speed();
        let actor = self.actor;
        self.congress_targets(issue)
            .into_iter()
            .flat_map(move |target| {
                [true, false]
                    .into_iter()
                    .map(move |support| Resolution { target, support })
                    .filter(move |choice| choice.allows_voter(actor))
                    .flat_map(move |choice| {
                        (1..=u8::MAX)
                            .map(move |votes| Vote { choice, votes })
                            .take_while(move |v| v.cost(speed) <= favor)
                    })
            })
    }

    pub fn competitions(&self) -> impl Iterator<Item = &'a c6_state::congress::Competition> + '_ {
        self.state
            .congress()
            .competitions
            .iter()
            .filter(|c| c.stage.current(c.start, c.end, self.state.turn()))
    }
    pub fn congress_resolutions(&self) -> &'a [c6_state::congress::Resolution] {
        // GetActiveResolutions is empty throughout either voting segment.
        // Outgoing modifiers still operate until normal adjudication.
        let congress = self.state.congress();
        if congress.agenda.is_empty() {
            &congress.resolutions
        } else {
            &[]
        }
    }

    pub fn next_congress(&self) -> Option<u32> {
        let turn = self.state.congress().next_session;
        (turn > 0).then_some(turn)
    }
}
