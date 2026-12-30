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
    /// Direct grants suspend barbarian activation before units refresh.
    /// Progress completions can also arrive later, during a raid.
    pub activation_grant: bool,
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
