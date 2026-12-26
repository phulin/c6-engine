//! Locations eligible for natural events, their histories and permanent plot yields.
use c6_core::{PlotId, Yields};
use c6_rules::disasters::{Intensity, Severity, Source};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disasters {
    pub intensity: Intensity,
    pub rivers: Vec<River>,
    pub volcanoes: Vec<Volcano>,
    pub history: Vec<Occurrence>,
    pub(crate) fertility: Vec<(PlotId, Yields)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct River {
    pub id: u32,
    /// A major can discover a river anywhere along it, including stretches
    /// without floodplains. River IDs follow map insertion order.
    pub banks: Vec<PlotId>,
    pub named: bool,
    pub floods: [u32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volcano {
    pub plot: PlotId,
    pub named: bool,
    pub active_since: Option<u32>,
    pub eruptions: [u32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Occurrence {
    pub turn: u32,
    pub source: Source,
    pub severity: Severity,
    pub plot: PlotId,
    pub river: Option<u32>,
    pub mitigated: bool,
    pub fertility_added: u32,
    pub population_lost: u32,
    pub units_lost: u32,
}

impl Disasters {
    pub fn fertility(&self, plot: PlotId) -> Yields {
        self.fertility
            .binary_search_by_key(&plot, |e| e.0)
            .map_or(Yields::ZERO, |i| self.fertility[i].1)
    }
    pub fn river(&self, id: u32) -> Option<&River> {
        self.rivers
            .binary_search_by_key(&id, |r| r.id)
            .ok()
            .map(|i| &self.rivers[i])
    }
}
