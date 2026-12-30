//! A work follows its host city through transfers of ownership.
use c6_core::{BuildingKind, CityId, UnitId};
use c6_rules::{GreatPersonClass, WorkKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Venue {
    Building(BuildingKind),
    Wonder(c6_core::WonderKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub city: CityId,
    pub venue: Venue,
    pub index: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authorship {
    pub id: c6_rules::works::WorkId,
    pub origin: c6_core::PlayerId,
    pub turn: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub authorship: Option<Authorship>,
    /// Stock relic definition index (zero based).
    #[serde(default)]
    pub relic: Option<u8>,
    #[serde(default)]
    pub artifact: Option<crate::state::archaeology::Artifact>,
    pub kind: WorkKind,
    pub creator: UnitId,
    pub slot: Slot,
    pub movable_on: u32,
}

/// The label stored in the global Great Work list. Player grants with
/// no RelicSource argument (including Great People) have an empty label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelicSource {
    Unspecified,
    TribalVillage,
    NaturalWonder,
    ReligiousUnit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relic {
    pub index: u8,
    pub origin: c6_core::PlayerId,
    pub turn: u32,
    pub source: RelicSource,
}

/// A proposal follows a particular work even when its owner changes venues.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkIdentity {
    Authored(c6_rules::works::WorkId),
    Product(c6_rules::works::Product, u8),
    Relic(u8),
    Artifact { site: c6_core::PlotId, turn: u32 },
}
impl Work {
    pub fn identity(&self) -> Option<WorkIdentity> {
        if let WorkKind::Product(k, i) = self.kind {
            return Some(WorkIdentity::Product(k, i));
        }
        if let Some(a) = self.authorship {
            return Some(WorkIdentity::Authored(a.id));
        }
        if let Some(r) = self.relic {
            return Some(WorkIdentity::Relic(r));
        }
        self.artifact.map(|a| WorkIdentity::Artifact {
            site: a.site.plot,
            turn: a.turn,
        })
    }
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

pub(in crate::state) fn points<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Points, D::Error> {
    read(de, 0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Park {
    /// The original founder supplies any dedication multiplier after conquest.
    pub founder: c6_core::PlayerId,
    pub city: CityId,
    /// North, west, east, south. The southern plot is the base tile.
    pub plots: [c6_core::PlotId; 4],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    pub unit: UnitId,
    pub name: String,
    pub level: i32,
    pub sales: i32,
    /// XP2 latches each flag on the first *unsuccessful* advancement
    /// at that cap. Reaching level four alone sets neither flag.
    pub max_level: bool,
    pub max_promotions: bool,
    pub played: Vec<c6_core::PlotId>,
}

/// XP2 recomputes visits from each civilization when the destination
/// applies tourism. Other destinations keep their previous count until then.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourismFlow {
    /// Last CheckForDominance estimate. Zero means already dominant.
    pub turns_until_dominant: Option<u32>,
    pub fraction_q8: u8,
    pub visitors: i32,
}

/// The performer's historic moment survives retirement and changes of host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstConcert {
    pub turn: u32,
    pub plot: c6_core::PlotId,
    pub unit: c6_core::UnitKind,
    pub city_name: String,
    pub world_first: bool,
    pub era_score: u32,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourismProgress {
    pub first_concert: Option<FirstConcert>,
    /// Player-owned history, retained when a plot changes hands.
    pub locations: Vec<TourismLocation>,
    /// Sampled by ApplyTourism, reused between activations by ComputeTourismOn.
    pub alliance_q8: i64,
    #[serde(default)]
    pub bands: Vec<crate::state::works::Band>,
    pub from: Vec<TourismFlow>,
    pub departed: i32,
    /// Own staycationers before civic progress at the start of DoCulture.
    pub last_domestic: i32,
    /// Known visitors at the last dominance check, before later concerts.
    pub last_visitors: i32,
    pub dominant_over: c6_core::BitMask64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourismLocation {
    pub plot: c6_core::PlotId,
    pub lifetime: i32,
    pub visitors: i32,
}
