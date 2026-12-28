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
    /// Registration order breaks ties in the shared random event draw.
    pub reactors: Vec<Reactor>,
    pub storms: Vec<Storm>,
    pub droughts: Vec<Drought>,
    /// In activation order, referencing the original event in history.
    pub active_fires: Vec<usize>,
    /// Plot-sorted sparse index into the XP2 extra yields in first-write order.
    fertility_index: Vec<(PlotId, u32)>,
    fertility: Vec<Yields>,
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
    pub end_turn: u32,
    pub current: PlotId,
    pub direction: Option<c6_core::Direction>,
    pub source: Source,
    pub severity: Severity,
    pub plot: PlotId,
    pub river: Option<u32>,
    pub mitigated: bool,
    pub spread: bool,
    /// XP2 counts successful structural damage applications, not unique plots.
    pub tiles_damaged: u32,
    pub fertility_added: i32,
    pub population_lost: u32,
    pub units_lost: u32,
}

impl Occurrence {
    pub fn new(turn: u32, source: Source, severity: Severity, plot: PlotId) -> Self {
        Self {
            turn,
            end_turn: turn,
            current: plot,
            direction: None,
            source,
            severity,
            plot,
            river: None,
            mitigated: false,
            spread: false,
            tiles_damaged: 0,
            fertility_added: 0,
            population_lost: 0,
            units_lost: 0,
        }
    }
}

/// Inactive weather retains its last location and affected plots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Storm {
    /// Citizen name collection index in the nearest major civilization.
    pub name: Option<(c6_core::PlayerId, u8)>,
    pub history: usize,
    pub active: bool,
    /// Center on formation and after each movement turn, including expiry.
    pub turn_end_plots: Vec<PlotId>,
    /// First hits in traversal order, beginning with the first move.
    pub affected: Vec<PlotId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drought {
    pub history: usize,
    pub active: bool,
    pub plots: [PlotId; 7],
}

impl Disasters {
    pub fn drought_at(&self, p: PlotId) -> bool {
        self.droughts
            .iter()
            .any(|d| d.active && d.plots.contains(&p))
    }

    pub fn fertility(&self, plot: PlotId) -> Yields {
        self.fertility_entry(plot).unwrap_or(Yields::ZERO)
    }

    /// Ignition registers a plot before the first positive yield.
    pub fn fertility_entry(&self, plot: PlotId) -> Option<Yields> {
        self.fertility_index(plot).map(|i| self.fertility[i])
    }

    /// Stable even when a drought removes the last positive yield.
    pub fn fertility_index(&self, plot: PlotId) -> Option<usize> {
        self.fertility_index
            .binary_search_by_key(&plot, |e| e.0)
            .ok()
            .map(|i| self.fertility_index[i].1 as usize)
    }

    pub(crate) fn add_fertility(&mut self, plot: PlotId, delta: Yields) {
        match self.fertility_index.binary_search_by_key(&plot, |e| e.0) {
            Ok(i) => self.fertility[self.fertility_index[i].1 as usize] += delta,
            Err(i) => {
                self.fertility_index
                    .insert(i, (plot, self.fertility.len() as u32));
                self.fertility.push(delta);
            }
        }
    }

    pub fn river(&self, id: u32) -> Option<&River> {
        self.rivers
            .binary_search_by_key(&id, |r| r.id)
            .ok()
            .map(|i| &self.rivers[i])
    }
}

/// Age survives pillage and repair. A transfer constructs a fresh reactor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reactor {
    pub city: c6_core::CityId,
    pub building: c6_core::BuildingKind,
    pub plot: PlotId,
    pub age: u32,
    pub last_accident_turn: Option<u32>,
}
