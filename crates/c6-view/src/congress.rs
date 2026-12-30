//! Congress rights and announced results. Ballots stay private until adjudication.
use super::PlayerView;
use c6_sim::state::congress::{Emergency, EmergencyKey, Issue, Resolution, Vote};

impl<'a> PlayerView<'a> {
    pub fn emergency_proposals(&self) -> impl Iterator<Item = EmergencyKey> + '_ {
        c6_sim::diplomacy::congress::emergency::proposals(self.world.state(), self.actor)
    }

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

    /// All affordable ballots for a pending issue, including the free
    /// first vote. Each submission changes the budget for later issues.
    pub fn iter_congress_votes(&self, issue: Issue) -> impl Iterator<Item = Vote> + '_ {
        let favor = self.player.diplomatic_favor;
        let speed = self.world.state().game_speed();
        let actor = self.actor;
        self.congress_targets(issue)
            .into_iter()
            .flat_map(move |target| {
                [true, false]
                    .into_iter()
                    .map(move |support| Resolution { target, support })
                    .filter(move |choice| choice.allows_voter(actor))
                    .flat_map(move |choice| {
                        (1..=u16::MAX)
                            .map(move |votes| Vote { choice, votes })
                            .take_while(move |v| v.cost(speed) <= favor)
                    })
            })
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

    pub fn next_congress(&self) -> Option<u32> {
        let turn = self.world.state().congress().next_session;
        (turn > 0).then_some(turn)
    }
}

use c6_core::PlayerId;
use c6_sim::state::congress::{Decision, Target};

/// A published decision. Voters who have not met the observer are anonymous.
/// An absent vote is a living delegation that did not participate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CongressResult {
    pub turn: u32,
    pub outcome: Resolution,
    pub selections: Vec<(Option<PlayerId>, Option<Vote>)>,
}

impl CongressResult {
    /// Option A and B totals, or votes for and against a discussion.
    pub fn totals(&self) -> (u32, u32) {
        self.selections
            .iter()
            .filter_map(|(_, v)| *v)
            .fold((0, 0), |(a, b), vote| {
                if vote.choice.support {
                    (a + u32::from(vote.votes), b)
                } else {
                    (a, b + u32::from(vote.votes))
                }
            })
    }
}

impl PlayerView<'_> {
    fn publish_decision(&self, decision: &Decision) -> CongressResult {
        let selections = self
            .world
            .state()
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == c6_sim::state::PlayerKind::Major)
            .map(|(id, _)| {
                let known = self.actor == id || self.has_met(id) || !self.player.alive;
                let vote = decision
                    .ballots
                    .iter()
                    .find(|(voter, _)| *voter == id)
                    .map(|(_, v)| *v);
                (known.then_some(id), vote)
            })
            .collect();
        CongressResult {
            turn: decision.turn,
            outcome: decision.outcome,
            selections,
        }
    }

    /// The latest meeting is reviewed separately from still-binding laws.
    /// An intervening special meeting reports only its own discussions.
    pub fn congress_review(&self) -> impl Iterator<Item = CongressResult> + '_ {
        let c = self.world.state().congress();
        let turn = c.review.last_regular.max(c.last_special_session);
        c.review
            .resolutions
            .iter()
            .chain(&c.review.discussions)
            .filter(move |d| c.agenda.is_empty() && Some(d.turn) == turn)
            .map(|d| self.publish_decision(d))
    }

    /// At the next regular opening each outgoing resolution becomes the
    /// previous vote of its type, even when it returns on the new ballot.
    pub fn previous_resolution(&self, issue: Issue) -> Option<CongressResult> {
        self.world
            .state()
            .congress()
            .review
            .previous
            .iter()
            .find(|d| d.outcome.target.issue() == issue)
            .map(|d| self.publish_decision(d))
    }

    pub fn active_discussions(&self) -> impl Iterator<Item = CongressResult> + '_ {
        let c = self.world.state().congress();
        c.review
            .discussions
            .iter()
            .filter(move |d| {
                c.agenda.is_empty()
                    && d.outcome.support
                    && match d.outcome.target {
                        Target::Emergency(key) => c
                            .emergency(key)
                            .is_some_and(|e| e.start == d.turn && e.accepting_scores()),
                        Target::Competition(kind) => c
                            .competition(kind)
                            .is_some_and(|e| e.start == d.turn && e.accepting_scores()),
                        _ => false,
                    }
            })
            .map(|d| self.publish_decision(d))
    }

    /// XP2 reports zero on the day of a regular session and while overdue.
    pub fn turns_until_congress(&self) -> u32 {
        let c = self.world.state().congress();
        let turn = self.world.state().turn();
        if c.review.last_regular == Some(turn) {
            return 0;
        }
        let interval = self
            .world
            .state()
            .game_speed()
            .half(c6_sim::diplomacy::congress::INTERVAL as i32) as u32;
        c.next_session.max(interval).saturating_sub(turn)
    }

    /// Team progress uses the best living member and never displays a debt.
    /// Reaching the threshold is checked separately on team activation.
    pub fn diplomatic_victory_progress(&self) -> Option<(i32, i32)> {
        if !self.world.state().victory_options().diplomacy
            || self.player.kind != c6_sim::state::PlayerKind::Major
        {
            return None;
        }
        let points = self
            .world
            .state()
            .players()
            .iter()
            .filter(|(id, p)| p.alive && self.world.state().same_team(*id, self.actor))
            .map(|(_, p)| p.diplomatic_victory_points)
            .fold(0, i32::max);
        Some((points, c6_sim::state::congress::DIPLOMATIC_VICTORY_POINTS))
    }
}

impl PlayerView<'_> {
    /// Only the viewing seat's own unannounced choices are projected.
    /// A zero count on a resolution denotes a selection without votes.
    pub fn congress_ballot(&self, issue: Issue) -> Option<Vote> {
        let c = self.world.state().congress();
        c.ballot(self.actor, issue).or_else(|| {
            c.selection(self.actor, issue)
                .map(|choice| Vote { choice, votes: 0 })
        })
    }

    pub fn iter_congress_selections(&self, issue: Issue) -> impl Iterator<Item = Resolution> {
        c6_sim::diplomacy::congress::selections(self.rules(), self.world.state(), self.actor, issue)
            .into_iter()
            .flat_map(|target| [true, false].map(|support| Resolution { target, support }))
    }

    pub fn congress_delegate(&self) -> c6_sim::state::congress::Delegate {
        self.world
            .state()
            .congress()
            .delegate(self.actor)
            .cloned()
            .unwrap_or_default()
    }

    pub fn congress_review_due(&self) -> bool {
        let d = self.congress_delegate();
        let turn = Some(self.world.state().turn());
        d.review_notice == turn
            && d.considered != turn
            && self.emergency_proposals().next().is_some()
    }

    pub fn discussion_options(
        &self,
    ) -> impl Iterator<
        Item = (
            EmergencyKey,
            Option<c6_sim::diplomacy::congress::emergency::Restriction>,
        ),
    > + '_ {
        c6_sim::diplomacy::congress::emergency::options(self.world.state(), self.actor)
    }

    pub fn can_call_special_session(&self) -> bool {
        c6_sim::diplomacy::congress::emergency::can_call(self.world.state())
    }

    pub fn turns_until_special_meeting(&self) -> u32 {
        let interval = self.world.state().game_speed().half(15) as u32;
        let last = self.world.state().congress().last_special_session;
        last.map_or(interval - 1, |t| t.saturating_add(interval))
            .saturating_sub(self.world.state().turn())
    }

    pub fn discussion_participants(&self, key: EmergencyKey) -> Option<(PlayerId, PlayerId)> {
        let c = self.world.state().congress();
        if !c.agenda.contains(&Issue::Emergency(key))
            || !c.emergency(key)?.voting_eligible(self.actor)
        {
            return None;
        }
        c.proposals
            .iter()
            .find(|(_, k)| *k == key)
            .map(|(id, _)| (*id, key.target))
    }
}
