//! Player operations. The popup sends each selection and ballot separately
//! from SubmitTurn and the subsequent end-turn action.
use super::{emergency, major, targets};
use crate::GameEvent;
use crate::WorldMut;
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

#[derive(Clone, Copy, Debug)]
pub(crate) enum Operation {
    Desire(bool),
    Consider,
    Select(Resolution),
    Cast(Vote, i32),
    Propose(EmergencyKey),
    Submit,
}

fn discussion(s: &GameState, participants: Option<(PlayerId, PlayerId)>) -> Option<Target> {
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

pub(crate) fn prepare(
    r: &CompiledRules,
    s: &GameState,
    id: PlayerId,
    order: Order,
) -> Result<Operation, &'static str> {
    let cast = |choice: Resolution, count: i32| {
        let favor = s.players().get(id).unwrap().diplomatic_favor;
        let scale = s.game_speed().adjust(5);
        let limit = (((4.0 * favor.max(0) as f32 / scale as f32 + 1.0).sqrt() + 1.0) * 0.5) as u32;
        let votes = count.unsigned_abs().min(limit) as u16;
        let mut vote = Vote { choice, votes };
        let cost = vote.cost(s.game_speed());
        // The resolution setter clamps negative votes to zero *after*
        // computing the charge. Discussion counts retain their sign.
        if count < 0 && !matches!(choice.target, Target::Emergency(_) | Target::Competition(_)) {
            vote.votes = 0;
        }
        Operation::Cast(vote, cost)
    };
    Ok(match order {
        Order::IndicateDesire(wants) => Operation::Desire(wants),
        Order::Consider => Operation::Consider,
        Order::SubmitTurn => Operation::Submit,
        Order::SelectDiscussion(key) => {
            if !emergency::can_call(s) {
                return Err("special session unavailable");
            }
            Operation::Propose(key)
        }
        Order::SelectResolution(choice) | Order::VoteResolution { choice, .. } => {
            let issue = choice.target.issue();
            if !super::selections(r, s, id, issue).contains(&choice.target) {
                return Err("unavailable resolution target");
            }
            if let Order::VoteResolution { votes, .. } = order {
                cast(choice, votes)
            } else {
                Operation::Select(choice)
            }
        }
        Order::VoteDiscussion {
            participants,
            votes,
        } => {
            let target = discussion(s, participants).ok_or("unknown discussion")?;
            cast(
                Resolution {
                    target,
                    support: votes > 0,
                },
                votes,
            )
        }
    })
}

pub(crate) fn apply(
    w: &mut WorldMut<'_>,
    id: PlayerId,
    op: Operation,
    events: &mut Vec<GameEvent>,
) {
    let turn = w.state().turn();
    let in_session = !w.state().congress().agenda.is_empty();
    match op {
        Operation::Propose(key) => emergency::submit(w, id, key, events),
        Operation::Desire(value) => w.edit_congress(|c| c.delegate_mut(id).wants_meeting = value),
        Operation::Consider => w.edit_congress(|c| c.delegate_mut(id).considered = Some(turn)),
        Operation::Submit => w.edit_congress(|c| {
            let d = c.delegate_mut(id);
            d.completed = Some(turn);
            d.submitted = in_session;
        }),
        Operation::Select(choice) => w.edit_congress(|c| {
            let votes = c.ballot(id, choice.target.issue()).map_or(0, |v| v.votes);
            c.set_ballot(id, Vote { choice, votes });
        }),
        Operation::Cast(vote, cost) => {
            w.player_mut(id).unwrap().change_diplomatic_favor(-cost);
            w.edit_congress(|c| c.set_ballot(id, vote));
        }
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
