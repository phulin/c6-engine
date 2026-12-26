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
    #[serde(default)]
    pub raid_score: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raided: Vec<ScoutReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expedition: Option<Expedition>,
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
    #[serde(default)]
    pub assault: bool,
}

/// The force released by a successful muster. Tactical decisions and
/// movement orders belong to the driver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    pub target: ScoutReport,
    pub assault: bool,
    pub members: Vec<UnitId>,
}

impl Tribe {
    pub fn assembling_assault(&self) -> bool {
        self.muster.map_or(!self.raided.is_empty(), |m| m.assault)
    }

    pub fn raid_target(&self, turn: u32) -> Option<ScoutReport> {
        if !self.alive || self.expedition.is_some() || self.last_recruit == Some(turn) {
            return None;
        }
        if let Some(m) = self.muster {
            return Some(m.target);
        }
        // Raided cities have priority. A tribe below the assault threshold
        // waits even if a new scouting report is also available.
        if let Some(target) = self.raided.last() {
            return (self.boldness >= 25).then_some(*target);
        }
        if self.boldness < self.name.raid_boldness() {
            return None;
        }
        self.delivered.last().copied()
    }
}
