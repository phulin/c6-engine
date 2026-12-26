//! Compact typed `Delta` records emitted by `WorldMut` on every state write.
//! `SimRuntime` consumes these to keep spatial indexes, visibility, and modifier
//! caches strictly synchronized without inspecting `EntityStore` internals.

use c6_core::{CityId, DistrictId, PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delta {
    OrderChanged {
        unit: UnitId,
    },
    PlayerChanged {
        player: PlayerId,
    },
    CityChanged {
        city: CityId,
    },
    PlayerAdded {
        player: PlayerId,
    },
    MapSurveyed {
        player: PlayerId,
    },
    FogUpdated {
        player: PlayerId,
    },
    TurnChanged,
    PhaseChanged,
    EraChanged,
    EraTransitionScheduled,
    GameplayRngAccessed,
    MapRngAccessed,
    PolicyRngAccessed,
    TradeRoutesChanged,
    CampsChanged,
    RegionsChanged,
    RaidCooldownChanged {
        target: PlayerId,
    },
    TribeChanged {
        tribe: c6_core::TribeId,
    },
    GreatPeopleChanged,
    ResearchTreeChanged,
    FreshWaterChanged,
    TreasuryChanged {
        player: PlayerId,
    },
    ArmyReportsChanged {
        player: PlayerId,
    },
    EspionageChanged {
        player: PlayerId,
    },
    ArsenalChanged {
        player: PlayerId,
    },
    WorksChanged {
        city: CityId,
    },
    ClimateChanged,
    CongressChanged,
    SightChanged {
        owner: PlayerId,
    },
    UnitSpawned {
        id: UnitId,
        owner: PlayerId,
        plot: PlotId,
    },
    UnitMoved {
        id: UnitId,
        owner: PlayerId,
        from: PlotId,
        to: PlotId,
    },
    UnitRemoved {
        id: UnitId,
        owner: PlayerId,
        plot: PlotId,
    },
    UnitChanged {
        id: UnitId,
        owner: PlayerId,
    },
    CaptureDecisionChanged {
        city: CityId,
    },
    CityFounded {
        id: CityId,
        owner: PlayerId,
        plot: PlotId,
    },
    CityOwnerChanged {
        id: CityId,
        old_owner: PlayerId,
        new_owner: PlayerId,
        plot: PlotId,
    },
    CityRemoved {
        id: CityId,
        owner: PlayerId,
        plot: PlotId,
    },
    CityTerritoryChanged {
        id: CityId,
        owner: PlayerId,
    },
    CityBuildingsChanged {
        id: CityId,
        owner: PlayerId,
    },
    DistrictChanged {
        id: DistrictId,
        city: CityId,
        owner: PlayerId,
        plot: PlotId,
    },
    /// District elevation is sampled only at a sight source.
    SightOriginChanged {
        plot: PlotId,
    },
    /// Terrain or features changed the height of a sight ray.
    SightGeometryChanged,
    PlotChanged {
        plot: PlotId,
    },
    DiplomaticOpinionChanged {
        a: PlayerId,
        b: PlayerId,
    },
    DiplomacyChanged {
        a: PlayerId,
        b: PlayerId,
    },
    ReligionChanged {
        player: PlayerId,
    },
    AgeChanged {
        player: PlayerId,
    },
    PlayerResearchChanged {
        player: PlayerId,
    },
    PlayerPoliciesChanged {
        player: PlayerId,
    },
    FullRebuild,
    CampCleared {
        player: PlayerId,
        plot: PlotId,
    },
    VillageClaimed {
        player: PlayerId,
        plot: PlotId,
    },
    ArchaeologyChanged,
    QuestsChanged,
}

/// Bitflag summary of which derived subsystems were dirtied by a batch of deltas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtyMask(u32);

impl DirtyMask {
    pub const EMPTY: Self = Self(0);
    pub const SPATIAL: u32 = 1 << 0;
    pub const VISIBILITY: u32 = 1 << 1;
    pub const MODIFIERS: u32 = 1 << 2;
    pub const AMENITIES: u32 = 1 << 3;
    pub const BOOSTS: u32 = 1 << 4;
    pub const SITE_REWARD: u32 = 1 << 5;

    #[inline]
    pub fn set(&mut self, bits: u32) {
        self.0 |= bits;
    }

    #[inline]
    pub const fn has(self, bits: u32) -> bool {
        (self.0 & bits) != 0
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub fn clear(&mut self) {
        self.0 = 0;
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeltaLog {
    entries: Vec<Delta>,
    spatial_cursor: usize,
    sight_cursor: usize,
    arrival_cursor: usize,
    dirty: DirtyMask,
}

impl DeltaLog {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn push(&mut self, delta: Delta) {
        match delta {
            Delta::CampCleared { .. } | Delta::VillageClaimed { .. } => {
                self.dirty.set(DirtyMask::SITE_REWARD)
            }
            Delta::OrderChanged { .. }
            | Delta::ArchaeologyChanged
            | Delta::CaptureDecisionChanged { .. }
            | Delta::MapSurveyed { .. }
            | Delta::FogUpdated { .. }
            | Delta::EraTransitionScheduled
            | Delta::TurnChanged
            | Delta::PhaseChanged
            | Delta::GameplayRngAccessed
            | Delta::MapRngAccessed
            | Delta::PolicyRngAccessed
            | Delta::RaidCooldownChanged { .. }
            | Delta::TribeChanged { .. }
            | Delta::RegionsChanged
            | Delta::CampsChanged => {}
            Delta::CityChanged { .. }
            | Delta::PlayerChanged { .. }
            | Delta::PlayerAdded { .. }
            | Delta::TradeRoutesChanged
            | Delta::ResearchTreeChanged
            | Delta::GreatPeopleChanged
            | Delta::FreshWaterChanged
            | Delta::EraChanged => self.dirty.set(DirtyMask::MODIFIERS | DirtyMask::BOOSTS),
            Delta::UnitSpawned { .. } | Delta::UnitMoved { .. } | Delta::UnitRemoved { .. } => {
                self.dirty
                    .set(DirtyMask::SPATIAL | DirtyMask::VISIBILITY | DirtyMask::BOOSTS);
            }
            Delta::UnitChanged { .. } => {
                self.dirty.set(DirtyMask::MODIFIERS);
            }
            Delta::CityFounded { .. }
            | Delta::CityOwnerChanged { .. }
            | Delta::CityRemoved { .. } => {
                self.dirty.set(
                    DirtyMask::SPATIAL
                        | DirtyMask::VISIBILITY
                        | DirtyMask::MODIFIERS
                        | DirtyMask::AMENITIES
                        | DirtyMask::BOOSTS,
                );
            }
            Delta::CityTerritoryChanged { .. } => {
                self.dirty
                    .set(DirtyMask::VISIBILITY | DirtyMask::AMENITIES | DirtyMask::BOOSTS);
            }
            Delta::CityBuildingsChanged { .. } | Delta::DistrictChanged { .. } => {
                self.dirty.set(
                    DirtyMask::VISIBILITY
                        | DirtyMask::MODIFIERS
                        | DirtyMask::AMENITIES
                        | DirtyMask::BOOSTS,
                );
            }
            Delta::PlotChanged { .. } => {
                self.dirty
                    .set(DirtyMask::VISIBILITY | DirtyMask::AMENITIES | DirtyMask::BOOSTS);
            }
            Delta::DiplomaticOpinionChanged { .. } => self.dirty.set(DirtyMask::MODIFIERS),
            Delta::DiplomacyChanged { .. } => {
                // Trade shipments, wars and changes in suzerainty all alter luxury access.
                self.dirty
                    .set(DirtyMask::VISIBILITY | DirtyMask::MODIFIERS | DirtyMask::AMENITIES);
            }
            Delta::SightOriginChanged { .. }
            | Delta::SightGeometryChanged
            | Delta::SightChanged { .. }
            | Delta::PlayerResearchChanged { .. } => {
                self.dirty
                    .set(DirtyMask::VISIBILITY | DirtyMask::MODIFIERS | DirtyMask::BOOSTS);
            }
            Delta::QuestsChanged | Delta::ClimateChanged | Delta::ArmyReportsChanged { .. } => {}
            Delta::EspionageChanged { .. } => self.dirty.set(DirtyMask::VISIBILITY),
            Delta::CongressChanged => self
                .dirty
                .set(DirtyMask::MODIFIERS | DirtyMask::BOOSTS | DirtyMask::AMENITIES),
            Delta::WorksChanged { .. }
            | Delta::ArsenalChanged { .. }
            | Delta::TreasuryChanged { .. }
            | Delta::ReligionChanged { .. }
            | Delta::AgeChanged { .. }
            | Delta::PlayerPoliciesChanged { .. } => {
                self.dirty.set(DirtyMask::MODIFIERS | DirtyMask::BOOSTS);
            }
            Delta::FullRebuild => {
                self.dirty.set(
                    DirtyMask::SPATIAL
                        | DirtyMask::VISIBILITY
                        | DirtyMask::MODIFIERS
                        | DirtyMask::AMENITIES
                        | DirtyMask::BOOSTS,
                );
            }
        }
        self.entries.push(delta);
    }

    /// Returns only the entries not yet consumed by `SimRuntime::sync_spatial`
    /// and advances the cursor so every delta is applied at most once.
    #[inline]
    pub fn take_unsynced_spatial(&mut self) -> &[Delta] {
        let start = self.spatial_cursor;
        self.spatial_cursor = self.entries.len();
        &self.entries[start..]
    }

    /// Consume one spawn, ownership transfer or move in command order.
    /// Advance before returning so the caller may append new arrivals
    /// (such as a teleport) while handling this one. Independent of sight
    /// publication and spatial-index synchronization.
    #[inline]
    pub fn next_arrival(&mut self) -> Option<(UnitId, PlayerId, PlotId)> {
        while let Some(&delta) = self.entries.get(self.arrival_cursor) {
            self.arrival_cursor += 1;
            match delta {
                Delta::UnitSpawned { id, owner, plot }
                | Delta::UnitMoved {
                    id,
                    owner,
                    to: plot,
                    ..
                } => return Some((id, owner, plot)),
                _ => {}
            }
        }
        None
    }

    #[inline]
    pub fn pending_sight(&self) -> &[Delta] {
        &self.entries[self.sight_cursor..]
    }

    /// A command can publish several intermediate footprints. Retain all
    /// deltas for spatial, waypoint and settlement consumers.
    #[inline]
    pub fn mark_sight_published(&mut self) {
        self.sight_cursor = self.entries.len();
    }

    #[inline]
    pub fn entries(&self) -> &[Delta] {
        &self.entries
    }

    #[inline]
    pub fn dirty(&self) -> DirtyMask {
        self.dirty
    }

    #[inline]
    pub fn clear(&mut self) {
        self.entries.clear();
        self.spatial_cursor = 0;
        self.sight_cursor = 0;
        self.arrival_cursor = 0;
        self.dirty.clear();
    }
}
