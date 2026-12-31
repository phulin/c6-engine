//! Public votes are recorded only after adjudication. Active effects,
//! review of the latest meeting and prior votes have different lifetimes.
use super::{Competition, Congress, Issue, Resolution, Vote, standings};
use c6_core::PlayerId;
use serde::{Deserialize, Serialize};

pub const DIPLOMATIC_VICTORY_POINTS: i32 = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub turn: u32,
    /// For a discussion, support is the pass/fail result including the
    /// requirement that at least one invited participant joined.
    pub outcome: Resolution,
    pub ballots: Vec<(PlayerId, Vote)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub last_regular: Option<u32>,
    pub resolutions: Vec<Decision>,
    pub discussions: Vec<Decision>,
    pub previous: Vec<Decision>,
}

impl Congress {
    /// Only the previous decision for each type is kept. An intervening
    /// special session never retires a resolution.
    pub fn begin_regular(&mut self, turn: u32) {
        let review = &mut self.review;
        review.last_regular = Some(turn);
        for decision in review.resolutions.drain(..) {
            let issue = decision.outcome.target.issue();
            review
                .previous
                .retain(|d| d.outcome.target.issue() != issue);
            review.previous.push(decision);
        }
        review.discussions.retain(|d| {
            d.outcome.support && matches!(d.outcome.target.issue(), Issue::Emergency(key)
                if self.emergencies.iter().any(|e| e.key == key && e.accepting_scores() && e.start == d.turn))
        });
    }

    pub fn record_decision(
        &mut self,
        turn: u32,
        outcome: Resolution,
        ballots: &[(PlayerId, Vote)],
    ) {
        let issue = outcome.target.issue();
        let mut ballots: Vec<_> = ballots
            .iter()
            .copied()
            .filter(|(_, vote)| vote.choice.target.issue() == issue)
            .collect();
        ballots.sort_by_key(|(id, _)| id.index());
        let decision = Decision {
            turn,
            outcome,
            ballots,
        };
        if !matches!(issue, Issue::Emergency(_)) {
            self.review.last_regular = Some(turn);
        }
        match issue {
            Issue::Competition(_) | Issue::Emergency(_) => {
                self.review.discussions.push(decision);
            }
            _ => {
                self.review.resolutions.push(decision);
            }
        }
    }
}

/// The UI displays one tier even when separate reward conditions stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    First,
    Top,
    Bottom,
    Unplaced,
}

impl Competition {
    pub fn tier(&self, actor: PlayerId) -> Option<Tier> {
        if self
            .entrants
            .iter()
            .any(|e| e.player == actor && e.score < 0)
        {
            return Some(Tier::Unplaced);
        }
        let place = standings(&self.entrants)
            .into_iter()
            .find(|p| p.actor == actor)?;
        Some(if place.first {
            Tier::First
        } else if place.top {
            Tier::Top
        } else if place.bottom {
            Tier::Bottom
        } else {
            Tier::Unplaced
        })
    }
}
