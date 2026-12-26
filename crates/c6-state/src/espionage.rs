//! Private per-player spy roster. Indices stay stable when a spy dies.
use c6_core::{CityId, PlayerId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mission {
    Travel,
    GainSources,
    Counterspy,
    SiphonFunds,
    StealTechBoost,
    SabotageProduction,
    DisruptRocketry,
    FomentUnrest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub mission: Mission,
    pub completes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Station {
    pub city: CityId,
    pub owner: PlayerId,
    pub sources_until: u32,
    pub assignment: Option<Assignment>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spy {
    pub rank: u8,
    #[serde(default)]
    pub promotions: c6_core::BitMask192,
    #[serde(default)]
    pub choices: c6_core::BitMask192,
    pub station: Option<Station>,
    pub captured_by: Option<PlayerId>,
}
