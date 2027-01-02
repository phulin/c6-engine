//! Recorded historical locations and artifacts survive changes in city ownership.
use c6_core::{BuildingKind, CityId, PlayerId, PlotId, UnitId};
use c6_rules::Era;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Village,
    Camp,
    Battle,
    Shipwreck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub plot: PlotId,
    pub source: Source,
    pub actor: PlayerId,
    pub era: Era,
    pub opponent: Option<(PlayerId, Era)>,
}

impl Record {
    pub fn oldest(self) -> Era {
        self.era
            .min(self.opponent.map_or(self.era, |(_, era)| era))
            .min(Era::Industrial)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// Index within the stock artifact definitions (five per era).
    pub kind: u8,
    pub origin: PlayerId,
    pub site: Record,
    pub turn: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub citizen: Option<crate::state::intelligence::CitizenId>,
    pub unit: UnitId,
    pub city: CityId,
    pub museum: BuildingKind,
    pub pending: Option<Artifact>,
}

/// One entry in creation order, including pending and no longer displayed finds.
/// The excavator's civilization supplies the name list even if another player
/// is credited or later acquires the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excavation {
    pub artifact: Artifact,
    pub excavator: PlayerId,
    pub citizen: Option<crate::state::intelligence::CitizenId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archaeology {
    pub moments: Vec<Record>,
    pub sites: Vec<Record>,
    pub land_generated: bool,
    pub sea_generated: bool,
    pub assignments: Vec<Assignment>,
    /// Artifacts count against the global pool even after a museum is lost.
    pub excavations: Vec<Excavation>,
    pub shipwreck_firsts: Vec<PlayerId>,
    /// Plot owner, excavator and turn of each peacetime foreign excavation.
    pub incursions: Vec<(PlayerId, PlayerId, u32)>,
}

impl Archaeology {
    pub fn excavation(&self, artifact: Artifact) -> Option<&Excavation> {
        self.excavations.iter().find(|row| {
            row.artifact.site.plot == artifact.site.plot && row.artifact.turn == artifact.turn
        })
    }

    pub fn definition_counts(&self) -> [u32; 25] {
        let mut counts = [0; 25];
        for row in &self.excavations {
            counts[usize::from(row.artifact.kind)] += 1;
        }
        counts
    }

    pub fn assignment(&self, unit: UnitId) -> Option<&Assignment> {
        self.assignments.iter().find(|a| a.unit == unit)
    }
    pub fn site(&self, plot: PlotId) -> Option<Record> {
        self.sites.iter().find(|site| site.plot == plot).copied()
    }
}

impl crate::state::GameState {
    pub fn archaeology(&self) -> &Archaeology {
        &self.archaeology
    }
}
