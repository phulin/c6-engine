//! A work follows its host city through transfers of ownership.
use c6_core::{BuildingKind, CityId, UnitId};
use c6_rules::{GreatPersonClass, WorkKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub city: CityId,
    pub building: BuildingKind,
    pub index: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// Stock relic definition index (zero based).
    #[serde(default)]
    pub relic: Option<u8>,
    pub kind: WorkKind,
    pub creator: UnitId,
    pub slot: Slot,
    pub movable_on: u32,
}

type Points = [i32; GreatPersonClass::COUNT];

fn read<'de, D: serde::Deserializer<'de>>(de: D, default: i32) -> Result<Points, D::Error> {
    if !de.is_human_readable() {
        return Points::deserialize(de);
    }
    let old = Vec::<i32>::deserialize(de)?;
    if old.len() != 5 && old.len() != GreatPersonClass::COUNT {
        return Err(serde::de::Error::custom("invalid Great Person class count"));
    }
    let mut values = [default; GreatPersonClass::COUNT];
    values[..old.len()].copy_from_slice(&old);
    Ok(values)
}

pub(crate) fn points<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Points, D::Error> {
    read(de, 0)
}
pub(crate) fn thresholds<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Points, D::Error> {
    read(de, 6000)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Park {
    pub city: CityId,
    pub plots: [c6_core::PlotId; 4],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    pub unit: UnitId,
    pub name: String,
    pub level: i32,
    pub sales: i32,
    pub played: Vec<c6_core::PlotId>,
}
