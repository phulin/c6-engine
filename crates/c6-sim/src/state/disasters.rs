//! Locations eligible for natural events, their histories and permanent plot yields.
use c6_core::{EntityId, PlotId, Yields};
use c6_rules::disasters::{Intensity, Severity, Source};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disasters {
    pub intensity: Intensity,
    pub rivers: Vec<River>,
    /// Plot-sorted, preserving registration order at each confluence.
    pub(crate) banks: Vec<(PlotId, u32)>,
    pub volcanoes: Vec<Volcano>,
    pub history: Vec<Occurrence>,
    /// Droughts, fires and meteor showers freeze a location at onset.
    /// Keep the uncommon strings out of the Copy damage records.
    pub locations: Vec<(usize, EventLocation)>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HazardName {
    Unnamed,
    /// Import with only the named flag available.
    Unspecified,
    Discovered(c6_core::PlayerId),
    Known(u16, c6_core::PlayerId),
}

impl HazardName {
    pub fn is_named(&self) -> bool {
        matches!(self, Self::Known(..) | Self::Unspecified)
    }
    pub(crate) fn index(&self) -> Option<u16> {
        if let Self::Known(id, _) = self {
            Some(*id)
        } else {
            None
        }
    }
    pub(crate) fn from_flag(named: bool) -> Self {
        if named {
            Self::Unspecified
        } else {
            Self::Unnamed
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct River {
    pub id: u32,
    /// A major can discover a river anywhere along it, including stretches
    /// without floodplains. River IDs follow map insertion order.
    pub banks: Vec<PlotId>,
    pub name: HazardName,
    pub floods: [u32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volcano {
    pub plot: PlotId,
    pub wonder: Option<c6_core::NaturalWonderKind>,
    /// Eyjafjallajökull registers two rims with one eruption history.
    pub other_rim: PlotId,
    pub name: HazardName,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventLocation {
    City(String),
    Continent(u8),
}

impl crate::state::GameState {
    /// ClimateData::GetActiveStormAtPlot checks the live footprint in storm
    /// registration order. First hits along the track do not mark a plot
    /// as occupied after the storm has moved on.
    pub fn active_storms_at<'a>(
        &'a self,
        plot: PlotId,
        observer: &'a crate::state::Player,
    ) -> impl Iterator<Item = &'a Occurrence> {
        let ds = &self.climate().disasters;
        let g = self.board().geometry();
        ds.storms.iter().filter(|s| s.active).filter_map(move |s| {
            let event = &ds.history[s.history];
            let center = event.current;
            if center.is_none() || plot.index() >= self.board().plot_count() {
                return None;
            }
            if center == plot && observer.discovered.contains(plot.index()) {
                return Some(event);
            }
            let row = c6_rules::weather::STORMS
                .iter()
                .find(|w| w.source == event.source && w.severity == event.severity)?;
            // Membership only. Damage traversal visits the center twice
            // in the radius-two list, but the storm occurs only once here.
            let covered = center == plot
                || match row.hexes {
                    3 => {
                        let ring = g.neighbors_raw(center);
                        plot == ring[0] || plot == ring[5]
                    }
                    7 => g.is_adjacent(center, plot),
                    19 => g.distance(center, plot) <= 2,
                    _ => false,
                };
            (covered
                && (observer.discovered.contains(plot.index())
                    || crate::disasters::storm_footprint(self.board(), center, row.hexes)
                        .iter()
                        .any(|p| observer.discovered.contains(p.index()))))
            .then_some(event)
        })
    }

    /// Climate::GetDroughtName and GetOneOffName include minors and free
    /// cities. Plot ownership gives no preference, even on a tie.
    pub fn disaster_location(&self, plot: PlotId) -> EventLocation {
        let b = self.board();
        self.players()
            .iter()
            .filter(|(_, p)| p.alive)
            .flat_map(|(_, p)| p.cities_in_slot_order())
            .filter_map(|id| self.cities().get(id))
            .min_by_key(|c| b.geometry().distance(plot, c.plot))
            .map_or_else(
                || EventLocation::Continent(b.continent(plot)),
                |c| EventLocation::City(c.name.clone()),
            )
    }

    /// All stock sources modeled here are untriggered. Spreads can precede
    /// the regular event, including multiple ignitions on the same turn.
    pub fn current_random_event(&self) -> Option<&Occurrence> {
        self.climate()
            .disasters
            .events_for_turn(self.turn())
            .find(|e| !e.spread)
    }

    /// The plot lookup includes spread and checks the origin, never a
    /// storm's moving center or the footprint of an earlier event.
    pub fn current_random_event_at(&self, plot: PlotId) -> Option<&Occurrence> {
        self.climate()
            .disasters
            .events_for_turn(self.turn())
            .find(|e| e.plot == plot)
    }

    /// Multi-plot volcanic wonders share a single eruption history.
    pub fn volcano_at(&self, plot: PlotId) -> Option<&Volcano> {
        // A cleared feature keeps its registration. Adding another at the
        // same coordinate replaces the lookup, leaving the older event source.
        self.climate()
            .disasters
            .volcanoes
            .iter()
            .rev()
            .find(|v| v.plot == plot || plot.is_some() && v.other_rim == plot)
    }

    /// XP2 IsAffectedByEruption. The global event ends immediately, but
    /// the latest eruption at each site persists for one to three turns.
    /// Damage and fertility are applied only on the event turn.
    pub fn eruption_at(&self, plot: PlotId) -> Option<(Severity, u32)> {
        let d = &self.climate().disasters;
        let b = self.board();
        let status = |v: &Volcano| {
            let e = d.history.iter().rev().find(|e| {
                e.plot == v.plot
                    && matches!(
                        e.source,
                        Source::Volcano
                            | Source::Kilimanjaro
                            | Source::Vesuvius
                            | Source::Eyjafjallajokull
                    )
            })?;
            let elapsed = self.turn().checked_sub(e.turn)?;
            let duration = match e.severity {
                Severity::Minor => 1,
                Severity::Major => 2,
                Severity::Extreme => 3,
                Severity::Phase(_) => return None,
            };
            (elapsed < duration).then(|| (e.severity, duration - elapsed))
        };
        if let Some(v) = self.volcano_at(plot) {
            return status(v);
        }
        if b.is_impassable(plot)
            || b.floodplain(plot)
                .and_then(|f| d.river(f.river))
                .is_some_and(|r| r.name.is_named())
        {
            return None;
        }
        b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .find_map(|p| self.volcano_at(p).and_then(status))
    }
}

impl Disasters {
    pub fn events_for_turn(&self, turn: u32) -> impl Iterator<Item = &Occurrence> {
        self.history.iter().filter(move |e| e.turn == turn)
    }

    pub fn historical_location(&self, index: usize) -> Option<&EventLocation> {
        self.locations
            .binary_search_by_key(&index, |e| e.0)
            .ok()
            .map(|i| &self.locations[i].1)
    }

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

    pub(in crate::state) fn add_fertility(&mut self, plot: PlotId, delta: Yields) {
        match self.fertility_index.binary_search_by_key(&plot, |e| e.0) {
            Ok(i) => self.fertility[self.fertility_index[i].1 as usize] += delta,
            Err(i) => {
                self.fertility_index
                    .insert(i, (plot, self.fertility.len() as u32));
                self.fertility.push(delta);
            }
        }
    }

    pub(crate) fn rivers_at(&self, plot: PlotId) -> impl Iterator<Item = &River> {
        let start = self.banks.partition_point(|&(p, _)| p < plot);
        self.banks[start..]
            .iter()
            .take_while(move |&&(p, _)| p == plot)
            .filter_map(|&(_, id)| self.river(id))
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
