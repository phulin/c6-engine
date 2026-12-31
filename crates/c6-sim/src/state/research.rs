//! Generated nodes are shared by all players and never rerolled on load.
use crate::state::{GameState, Player};
use c6_core::{BitMask128, CivicKind, TechKind};
use c6_rules::{CivicDef, Era, TechDef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Research {
    pub techs: Vec<Node>,
    pub civics: Vec<Node>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub index: u16,
    /// Base cost before applying the world-era multiplier.
    pub cost: i32,
    #[serde(with = "words")]
    pub prereqs: BitMask128,
    /// Maximum column size is seven (six plus the overflow entry).
    pub rolled: [u8; 7],
}

impl Node {
    /// All prerequisites are required for a direct selection. This also
    /// suffices to reveal a hidden node, even before a later boost.
    pub fn available(self, known: BitMask128, repeatable: bool) -> bool {
        (!known.contains(self.index as usize) || repeatable) && known.is_superset(self.prereqs)
    }
}

/// State of the affected tree at OnTechAdded / OnCivicCompleted. A later
/// boost in the same command may complete another node before the NPC acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub completion: crate::state::reports::ResearchCompletion,
    #[serde(with = "words")]
    pub known: BitMask128,
}

impl GameState {
    pub fn research(&self) -> Option<&Research> {
        self.research.as_ref()
    }

    pub fn technology_node(&self, d: &TechDef) -> Node {
        let index = d.kind.index() as u16;
        if d.era == Era::Future
            && let Some(n) = self
                .research()
                .and_then(|tree| tree.techs.iter().find(|n| n.index == index))
        {
            return *n;
        }
        Node {
            index,
            cost: d.cost,
            prereqs: d.prereqs,
            rolled: [u8::MAX; 7],
        }
    }

    pub fn civic_node(&self, d: &CivicDef) -> Node {
        let index = d.kind.index() as u16;
        if d.era == Era::Future
            && let Some(n) = self
                .research()
                .and_then(|tree| tree.civics.iter().find(|n| n.index == index))
        {
            return *n;
        }
        Node {
            index,
            cost: d.cost,
            prereqs: d.prereqs,
            rolled: [u8::MAX; 7],
        }
    }
}

impl Player {
    /// Active selection followed by pending research in play order.
    pub fn tech_queue(&self) -> impl Iterator<Item = TechKind> + '_ {
        self.current_tech
            .into_iter()
            .chain(self.queued_techs.iter().copied())
    }

    pub fn civic_queue(&self) -> impl Iterator<Item = CivicKind> + '_ {
        self.current_civic
            .into_iter()
            .chain(self.queued_civics.iter().copied())
    }

    pub fn technology_revealed(&self, kind: TechKind, node: Node) -> bool {
        self.has_tech(kind)
            || self.tech_boosts.contains(kind.index())
            || node.prereqs.is_empty()
            || self.techs.0 & node.prereqs.0 != 0
    }
    pub fn civic_revealed(&self, kind: CivicKind, node: Node) -> bool {
        self.has_civic(kind)
            || self.civic_boosts.contains(kind.index())
            || node.prereqs.is_empty()
            || self.civics.0 & node.prereqs.0 != 0
    }
}

// Future edges always reach technology IDs beyond 63. Keep snapshots
// compatible with JSON values, whose number storage is limited to u64.
mod words {
    use super::*;
    pub(super) fn serialize<S: serde::Serializer>(
        mask: &BitMask128,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        [mask.0 as u64, (mask.0 >> 64) as u64].serialize(s)
    }
    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<BitMask128, D::Error> {
        let [lo, hi] = <[u64; 2]>::deserialize(d)?;
        Ok(BitMask128(u128::from(lo) | (u128::from(hi) << 64)))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: usize,
    pub next: usize,
    pub turns: i32,
    pub index: u16,
    #[serde(with = "words")]
    pub prereqs: BitMask128,
    pub solo: i32,
    pub full: i32,
    pub leaf: bool,
}

pub fn aggregate(rows: &mut [Entry], known: BitMask128, tech: bool) {
    let mut referenced = 0;
    for row in rows.iter() {
        referenced |= row.prereqs.0
    }
    for i in 0..rows.len() {
        rows[i].leaf = !BitMask128(referenced).contains(i);
        if rows[i].turns <= 0 {
            continue;
        }
        // A tech retains its own negative score outside the time
        // horizon. Civics instead clamp each layer, including the goal.
        let mut total = if tech {
            rows[i].full
        } else {
            rows[i].solo.max(0) + (rows[i].full - rows[i].solo)
        };
        total += ancestors(rows, i, known, tech);
        rows[i].full = total;
    }
}

fn better(incumbent: Entry, other: Entry, tech: bool) -> bool {
    if tech {
        if incumbent.next == other.next && (incumbent.turns.signum() != other.turns.signum()) {
            return other.turns > incumbent.turns;
        }
        if incumbent.leaf != other.leaf {
            if incumbent.leaf && incumbent.id == incumbent.next && other.id != other.next {
                return false;
            }
            if other.leaf && other.id == other.next && incumbent.id != incumbent.next {
                return true;
            }
        }
    } else if incumbent.turns.signum() != other.turns.signum() {
        return other.turns > incumbent.turns;
    }
    other.full > incumbent.full
}

pub fn best(rows: &[Entry], tech: bool) -> Option<Entry> {
    winner(rows, tech, None)
}
fn winner(rows: &[Entry], tech: bool, done: Option<usize>) -> Option<Entry> {
    // On technology completion an owned alternative still outranks
    // the just-completed next step. Positive turns are checked afterwards.
    let alternative = rows
        .iter()
        .any(|r| (tech || r.turns != 0) && Some(r.next) != done);

    let mut choices = rows
        .iter()
        .filter(|r| r.turns != 0 && (!alternative || Some(r.next) != done))
        .collect::<Vec<_>>();
    choices.sort_unstable_by_key(|r| (r.index, r.id));
    choices
        .into_iter()
        .copied()
        .reduce(|a, b| if better(a, b, tech) { b } else { a })
}

fn ancestors(rows: &[Entry], i: usize, known: BitMask128, tech: bool) -> i32 {
    let mut total = 0;
    let mut layer = rows[i].prereqs;
    for _ in 1..3 {
        if tech {
            layer.0 &= !known.0
        }
        let mut next = BitMask128::EMPTY;
        for j in layer.iter_ones() {
            total += rows[j].solo.max(0);
            next.0 |= rows[j].prereqs.0
        }
        layer = next;
    }
    total
}

/// Standing research instructions supplied by an NPC at analysis time.
/// A grant resolves the existing ballot before subsequent boosts can fire.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ballot {
    pub techs: Vec<Entry>,
    pub civics: Vec<Entry>,
    pub target: Option<TechKind>,
    pub favored: Vec<TechKind>,
    pub contracts: Vec<(TechKind, i32)>,
}

impl Ballot {
    pub(crate) fn technology(&mut self, known: BitMask128, done: TechKind) -> Option<Entry> {
        for i in 0..self.techs.len() {
            if self.techs[i].turns <= 0 {
                continue;
            }
            let bonus = ancestors(&self.techs, i, known, true);
            let row = &mut self.techs[i];
            row.full += bonus;
            if self.favored.iter().any(|t| t.index() == i) {
                row.full = row.full * 3 >> 1;
            }
        }
        for &(t, value) in &self.contracts {
            if !known.contains(t.index())
                && let Some(row) = self.techs.get_mut(t.index())
                && row.turns != 0
                && row.full >= 0
            {
                row.full += value / 256 * 256;
            }
        }
        let entry = winner(&self.techs, true, Some(done.index())).filter(|e| e.turns > 0)?;
        Some(entry)
    }
    pub(crate) fn civic(&self, done: CivicKind) -> Option<usize> {
        winner(&self.civics, false, Some(done.index())).map(|e| e.next)
    }
}
