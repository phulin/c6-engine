use c6_core::PolicyKind;
use c6_rules::PolicySlotKind;
use serde::{Deserialize, Serialize};

/// A zero-based position within a particular slot class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPosition {
    pub slot: PolicySlotKind,
    pub index: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPlacement {
    pub position: PolicyPosition,
    pub policy: PolicyKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernmentReview {
    None,
    CivicUnlock,
    Considered,
}
