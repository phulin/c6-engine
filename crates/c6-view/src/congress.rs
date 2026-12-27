//! Congress rights and announced results. Ballots stay private until adjudication.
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

use c6_core::PlayerId;
use c6_state::congress::{Decision, Target};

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
            .state
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == c6_state::PlayerKind::Major)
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
        let c = self.state.congress();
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
        self.state
            .congress()
            .review
            .previous
            .iter()
            .find(|d| d.outcome.target.issue() == issue)
            .map(|d| self.publish_decision(d))
    }

    pub fn active_discussions(&self) -> impl Iterator<Item = CongressResult> + '_ {
        let c = self.state.congress();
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
        let c = self.state.congress();
        let turn = self.state.turn();
        if c.review.last_regular == Some(turn) {
            return 0;
        }
        let interval = self
            .state
            .game_speed()
            .half(c6_sim::diplomacy::congress::INTERVAL as i32) as u32;
        c.next_session.max(interval).saturating_sub(turn)
    }

    /// Team progress uses the best living member and never displays a debt.
    /// Reaching the threshold is checked separately on team activation.
    pub fn diplomatic_victory_progress(&self) -> Option<(i32, i32)> {
        if !self.state.victory_options().diplomacy
            || self.player.kind != c6_state::PlayerKind::Major
        {
            return None;
        }
        let points = self
            .state
            .players()
            .iter()
            .filter(|(id, p)| p.alive && self.state.same_team(*id, self.actor))
            .map(|(_, p)| p.diplomatic_victory_points)
            .fold(0, i32::max);
        Some((points, c6_state::congress::DIPLOMATIC_VICTORY_POINTS))
    }
}
