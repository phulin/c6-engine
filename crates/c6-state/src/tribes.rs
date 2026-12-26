use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::barbarians::TribeName;
use serde::{Deserialize, Serialize};

/// Stable chronological tribe records. Retired names matter to future draws,
/// and surviving units still have a tribe after their outpost is destroyed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tribe {
    pub name: TribeName,
    pub camp: PlotId,
    pub alive: bool,
    pub defender: UnitId,
    pub scout: UnitId,
    pub boldness: i32,
    pub military_count: i32,
    pub military_turns: u16,
    pub scout_turns: u8,
    #[serde(default)]
    pub report: Option<ScoutReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delivered: Vec<ScoutReport>,
    #[serde(default)]
    pub muster: Option<Muster>,
    #[serde(default)]
    pub needed: [u8; 4],
    #[serde(default)]
    pub last_recruit: Option<u32>,
}

/// The target belongs to the city owner at the time of the sighting.
/// Its center is supplied by the operation trigger even if only a farm was seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoutReport {
    pub city: CityId,
    pub plot: PlotId,
    pub owner: PlayerId,
    pub difficulty: c6_rules::Difficulty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Muster {
    pub target: ScoutReport,
    pub started: u32,
}

impl Tribe {
    pub fn raid_target(&self, turn: u32) -> Option<ScoutReport> {
        if !self.alive || self.last_recruit == Some(turn) {
            return None;
        }
        if let Some(m) = self.muster {
            return Some(m.target);
        }
        if self.boldness < self.name.raid_boldness() {
            return None;
        }
        self.delivered.last().copied()
    }
}
