//! Resolve all contests against the same favor balances, before refunds.
use c6_core::PlayerId;
use c6_state::{
    GameState, PlayerKind,
    congress::{Issue, Resolution, Target, Vote},
};

#[derive(Default)]
struct Side {
    votes: u32,
    largest: u32,
    first: Option<PlayerId>,
}
impl Side {
    fn rank(&self) -> (u32, u32, std::cmp::Reverse<usize>) {
        (
            self.votes,
            self.largest,
            std::cmp::Reverse(self.first.map_or(usize::MAX, |id| id.index())),
        )
    }
}

struct Entry {
    target: Target,
    votes: [u32; 2],
    spent: i32,
    balances: i32,
}
impl Entry {
    fn rank(
        &self,
        support: bool,
        order: usize,
    ) -> (
        u32,
        u32,
        i32,
        std::cmp::Reverse<i32>,
        std::cmp::Reverse<usize>,
    ) {
        use std::cmp::Reverse;
        // Positive IEEE-754 values have the same order as their bits. XP2
        // compares this fraction at single precision.
        let fraction = if self.balances == 0 {
            0.0
        } else {
            self.spent as f32 / self.balances as f32
        };
        (
            self.votes[support as usize],
            fraction.to_bits(),
            self.spent,
            Reverse(self.balances),
            Reverse(order),
        )
    }
}

/// Ballots are read in player order. XP2 uses the option A voters for
/// favor comparisons on both sides, including when option B wins.
pub(super) fn tally(
    s: &GameState,
    ballots: &[(PlayerId, Vote)],
    issue: Issue,
    targets: &[Target],
) -> Option<Resolution> {
    let mut sides = [Side::default(), Side::default()];
    let mut entries = Vec::<Entry>::new();
    for (id, p) in s
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    {
        let Some((_, vote)) = ballots
            .iter()
            .find(|(who, v)| *who == id && v.choice.target.issue() == issue)
        else {
            continue;
        };
        let Resolution { target, support } = vote.choice;
        let index = support as usize;
        let side = &mut sides[index];
        side.first.get_or_insert(id);
        side.votes += u32::from(vote.votes);
        let entry = if let Some(e) = entries.iter_mut().find(|e| e.target == target) {
            e
        } else {
            entries.push(Entry {
                target,
                votes: [0; 2],
                spent: 0,
                balances: 0,
            });
            entries.last_mut().unwrap()
        };
        entry.votes[index] += u32::from(vote.votes);
        side.largest = side.largest.max(entry.votes[index]);
        if support {
            entry.spent += vote.cost(s.game_speed());
            // CalculateWinningPlayer adds the running target spend again
            // for each supporter, in seat order, plus their remaining favor.
            entry.balances += entry.spent + p.diplomatic_favor;
        }
    }
    let support = sides[1].rank() > sides[0].rank();
    let target = entries
        .iter()
        .max_by_key(|e| {
            // ResolutionReligionTarget offers choices in founding order,
            // but GetChosenTargetIndices returns definition indices.
            let order = match e.target {
                Target::Religion(id) => {
                    s.religion_identity(id).map(|r| r.kind().definition_index())
                }
                _ => targets.iter().position(|t| *t == e.target),
            };
            e.rank(support, order.unwrap_or(usize::MAX))
        })?
        .target;
    Some(Resolution { target, support })
}

/// Discussions include signed votes from beneficiaries in the margin. Only
/// affirmative votes by invited participants count toward enrollment.
pub(super) fn discussion(
    issue: Issue,
    ballots: &[(PlayerId, Vote)],
    invitees: &[c6_state::congress::Entrant],
) -> Option<Vec<c6_state::congress::Entrant>> {
    let votes = ballots
        .iter()
        .filter(|(_, v)| v.choice.target.issue() == issue);
    let net: i32 = votes
        .clone()
        .map(|(_, v)| {
            if v.choice.support {
                i32::from(v.votes)
            } else {
                -i32::from(v.votes)
            }
        })
        .sum();
    if net <= 0 {
        return None;
    }
    let entrants: Vec<_> = invitees
        .iter()
        .copied()
        .filter(|e| {
            votes
                .clone()
                .any(|(id, v)| *id == e.player && v.choice.support)
        })
        .collect();
    (!entrants.is_empty()).then_some(entrants)
}

pub(super) fn refund_discussion(
    w: &mut c6_state::WorldMut<'_>,
    issue: Issue,
    ballots: &[(PlayerId, Vote)],
    passed: bool,
) {
    let speed = w.state().game_speed();
    for &(actor, vote) in ballots {
        if vote.choice.target.issue() == issue
            && vote.choice.support != passed
            && vote.cost(speed) != 0
        {
            let mut p = w.player_mut(actor).unwrap();
            p.set_diplomatic_favor(p.diplomatic_favor.saturating_add(vote.cost(speed)));
        }
    }
}
