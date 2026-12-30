//! Player operations. The popup sends each selection and ballot separately
//! from SubmitTurn and the subsequent end-turn action.
use super::{major, targets};

use crate::state::{
    GameState,
    congress::{EmergencyKey, Issue, Resolution, Target, Vote},
};
use c6_core::PlayerId;
use c6_rules::CompiledRules;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    IndicateDesire(bool),
    Consider,
    SelectResolution(Resolution),
    VoteResolution {
        choice: Resolution,
        votes: i32,
    },
    /// Both IDs are absent for the competition injected into a regular session.
    VoteDiscussion {
        participants: Option<(PlayerId, PlayerId)>,
        votes: i32,
    },
    SelectDiscussion(EmergencyKey),
    SubmitTurn,
}

pub(crate) fn discussion(
    s: &GameState,
    participants: Option<(PlayerId, PlayerId)>,
) -> Option<Target> {
    let c = s.congress();
    match participants {
        None => c.agenda.iter().find_map(|i| match i {
            Issue::Competition(kind) => Some(Target::Competition(*kind)),
            _ => None,
        }),
        Some((sender, target)) => c
            .proposals
            .iter()
            .find(|(id, key)| *id == sender && key.target == target)
            .filter(|(_, key)| c.agenda.contains(&Issue::Emergency(*key)))
            .map(|(_, key)| Target::Emergency(*key)),
    }
}

/// Resolution defaults replace even a selected option with zero votes.
/// An uncast competition vote is a single no. Special sessions abstain.
pub(super) fn defaults(r: &CompiledRules, s: &GameState, ballots: &mut Vec<(PlayerId, Vote)>) {
    ballots.retain(|(_, v)| v.votes != 0);
    for (id, _) in s.players().iter().filter(|(id, _)| major(s, *id)) {
        for &issue in &s.congress().agenda {
            if ballots
                .iter()
                .any(|(p, v)| *p == id && v.choice.target.issue() == issue)
            {
                continue;
            }
            let choice = match issue {
                Issue::Emergency(_) => continue,
                Issue::Competition(kind) => {
                    if !s
                        .congress()
                        .competition(kind)
                        .is_some_and(|c| c.score(id).is_some())
                    {
                        continue;
                    }
                    Resolution {
                        target: Target::Competition(kind),
                        support: false,
                    }
                }
                _ => {
                    let Some(&target) = targets::available(r, s, id, issue).first() else {
                        continue;
                    };
                    Resolution {
                        target,
                        support: true,
                    }
                }
            };
            ballots.push((id, Vote { choice, votes: 1 }));
        }
    }
}
