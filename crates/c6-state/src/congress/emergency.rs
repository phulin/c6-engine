//! A discussion is identified by both kind and target. Simultaneous aid
//! requests do not share entrants or scores.
use super::{Congress, Entrant, Stage};
use c6_core::PlayerId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyKind {
    DisasterAid,
    MilitaryAid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmergencyKey {
    pub kind: EmergencyKind,
    pub target: PlayerId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Emergency {
    pub key: EmergencyKey,
    pub stage: Stage,
    pub start: u32,
    pub end: u32,
    pub entrants: Vec<Entrant>,
}

impl Emergency {
    pub fn score(&self, id: PlayerId) -> Option<i32> {
        self.entrants
            .iter()
            .find(|e| e.player == id)
            .map(|e| e.score)
    }

    pub fn voting_eligible(&self, id: PlayerId) -> bool {
        self.key.target == id || self.score(id).is_some()
    }

    pub fn accepting_scores(&self) -> bool {
        matches!(self.stage, Stage::Approved | Stage::Active)
    }
}

impl Congress {
    pub fn emergency(&self, key: EmergencyKey) -> Option<&Emergency> {
        self.emergencies.iter().find(|e| e.key == key)
    }

    pub fn can_send_aid(&self, id: PlayerId) -> bool {
        self.emergencies
            .iter()
            .any(|e| e.stage == Stage::Active && e.score(id).is_some())
    }
}
