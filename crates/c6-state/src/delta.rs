//! Compact typed `Delta` records emitted by `WorldMut` on every state write.
//! `SimRuntime` consumes these to keep spatial indexes, visibility, and modifier
//! caches strictly synchronized without inspecting `EntityStore` internals.

use c6_core::{CityId, DistrictId, PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

/// XP2's economic manager sends a location only for ordinary construction
/// notices. A takeover and the research-time scan have no plot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnterpriseOpportunity {
    Industry(Option<PlotId>),
    Corporation(Option<PlotId>),
    Takeover,
}

/// Owner reports from Culture and the batch policy command. A restored
/// slot has no new enactment, even if the card moves within its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernmentEvent {
    PolicyCleared(c6_core::PolicyKind),
    PolicyEnacted(c6_core::PolicyKind),
    PolicyObsoleted(c6_core::PolicyKind),
    PoliciesChanged,
    AnarchyStarted,
    AnarchyEnded,
    GovernmentChanged(c6_core::GovernmentKind),
}

/// Reports from unit operations. The last charge is reported even
/// when the worker is removed before the command returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuilderReport {
    pub player: PlayerId,
    pub unit: UnitId,
    pub change: BuilderChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuilderChange {
    Improved {
        plot: PlotId,
        improvement: c6_core::ImprovementKind,
    },
    Charges {
        previous: u8,
        remaining: u8,
    },
    RemoveFeature {
        plot: PlotId,
    },
    HarvestResource {
        plot: PlotId,
    },
}

/// Private city reports in plot processing order. Worker counts include
/// locks. An owned improvement receives a separate start/stop signal at zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityPlotChange {
    Acquired,
    Released,
    Workers(u8),
    ImprovementWorked(bool),
    Purchased,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CityPlotReport {
    pub player: PlayerId,
    pub city: CityId,
    pub plot: PlotId,
    pub change: CityPlotChange,
}

/// Private notifications in WonderConstructionComplete order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WonderNotice {
    Completed {
        builder: Option<PlayerId>,
        plot: Option<PlotId>,
    },
    Failed {
        city: CityId,
        salvage: i32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonderReport {
    pub player: PlayerId,
    pub kind: c6_core::WonderKind,
    pub notice: WonderNotice,
}

/// Private notification for a new post on dispatch or successful return.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradingPostReport {
    pub player: PlayerId,
    pub city: CityId,
    pub plot: PlotId,
    pub immediate: bool,
}

/// Owner-only notifications from DoCityGrowth, in issue order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GrowthWarning {
    Starvation,
    FoodFocus,
    Housing,
    Amenities,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthReport {
    pub player: PlayerId,
    pub city: CityId,
    pub warning: GrowthWarning,
}

/// City cache reports. An added belief refreshes cities even when
/// their current majority differs from the religion in the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityReligionChange {
    Pantheon,
    Religion(Option<c6_core::ReligionId>),
    Followers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CityReligionReport {
    pub player: PlayerId,
    pub city: CityId,
    pub change: CityReligionChange,
}

/// Snapshot after one ChangePopulation call. A completed unit can
/// trigger several reports before the city's growth step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CityPopulationReport {
    pub player: PlayerId,
    pub city: CityId,
    pub population: u16,
}

/// Component receiving XP2's goody notification. A raid can trigger it
/// from another plot, and annexation has no activating unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VillageTrigger {
    Unit(UnitId),
    City(CityId),
}

/// The chosen subtype, independent of whether it could pay out (e.g.
/// a Eureka with no remaining technologies). Only for the receiving seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VillageReward {
    pub player: PlayerId,
    pub plot: PlotId,
    pub trigger: VillageTrigger,
    pub category: c6_rules::villages::Category,
    pub reward: c6_rules::villages::Reward,
    /// Target of a nearest-city grant, resolved at activation.
    pub nearest_city: Option<CityId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResearchCompletion {
    Technology {
        player: PlayerId,
        tech: c6_core::TechKind,
    },
    Civic {
        player: PlayerId,
        civic: c6_core::CivicKind,
    },
}

/// Improvements are stored in separate board layers but form one
/// improvement-type check for a scouting unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightImprovement {
    pub kind: c6_core::ImprovementKind,
    pub pillaged: bool,
    pub camp: bool,
    pub goody: bool,
}

impl SightImprovement {
    pub fn read(b: &crate::Board, p: PlotId) -> Self {
        Self {
            kind: b.improvement(p).unwrap_or(c6_core::ImprovementKind::NONE),
            pillaged: b.is_improvement_pillaged(p),
            camp: b.has_camp(p),
            goody: b.has_goody(p),
        }
    }

    pub fn remember(self, m: &mut crate::RememberedPlot) {
        m.improvement = self.kind;
        m.improvement_pillaged = self.pillaged;
        m.navigation &= !crate::RememberedPlot::BARBARIAN_CAMP;
        if self.camp {
            m.navigation |= crate::RememberedPlot::BARBARIAN_CAMP;
        }
    }

    pub fn present(self) -> bool {
        self.kind.is_some() || self.camp || self.goody
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightTerrain {
    pub terrain: c6_rules::Terrain,
    pub hills: bool,
    pub feature: c6_rules::Feature,
}

impl SightTerrain {
    pub fn read(b: &crate::Board, p: PlotId) -> Self {
        Self {
            terrain: b.terrain(p),
            hills: b.is_hills(p),
            feature: b.feature(p),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightDistrict {
    pub id: DistrictId,
    pub city: CityId,
    pub kind: c6_core::DistrictKind,
    pub completed: bool,
    pub active: bool,
    pub garrison: bool,
}

impl SightDistrict {
    pub fn elevated(self, r: &c6_rules::CompiledRules) -> bool {
        let def = r.district(self.kind);
        def.role == c6_rules::DistrictRole::Center || def.defensible && self.active && self.garrison
    }
}

impl From<&crate::District> for SightDistrict {
    fn from(d: &crate::District) -> Self {
        Self {
            id: d.id,
            city: d.city,
            kind: d.kind,
            completed: d.completed,
            active: d.completed && !d.pillaged,
            garrison: d.max_hp > 0,
        }
    }
}

/// Only retained when the placement footprint differs from current geometry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedSight {
    pub owner: PlayerId,
    pub member: crate::UnitInstance,
    pub origin: PlotId,
    pub range: u32,
    pub through: bool,
    pub kind: c6_core::UnitKind,
    pub plots: Box<[(PlotId, bool)]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllianceSight {
    None,
    Trait,
    Shared,
}

impl AllianceSight {
    pub fn resolve(self, has_trait: impl FnOnce() -> bool) -> bool {
        match self {
            Self::None => false,
            Self::Shared => true,
            Self::Trait => has_trait(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delta {
    AllianceSightChanged {
        donor: PlayerId,
        viewer: PlayerId,
        before: AllianceSight,
        after: AllianceSight,
        blocker: bool,
    },
    OrderChanged {
        unit: UnitId,
    },
    PlayerChanged {
        player: PlayerId,
    },
    CityChanged {
        city: CityId,
    },
    PlayerEliminated {
        player: PlayerId,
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
    IntelligenceChanged,
    MapRngAccessed,
    PolicyRngAccessed,
    TradeRoutesChanged,
    TradingPostCreated(TradingPostReport),
    CampsChanged,
    TribeFounded {
        tribe: c6_core::TribeId,
    },
    RegionsChanged,
    RaidCooldownChanged {
        target: PlayerId,
    },
    TribeChanged {
        tribe: c6_core::TribeId,
    },
    GreatPeopleChanged,
    ResearchTreeChanged,
    FreeCityResearchChanged,
    FirstImpressionsInitialized,
    /// Fired at the trigger, before any dedication points or chained unlocks.
    ResearchBoosted {
        player: PlayerId,
        reward: c6_rules::boosts::Reward,
        /// Whole Science or Culture when the boost fired.
        progress_before: i32,
    },
    Government {
        player: PlayerId,
        event: GovernmentEvent,
    },
    EnterpriseOpportunity {
        player: PlayerId,
        resource: c6_core::ResourceKind,
        opportunity: EnterpriseOpportunity,
    },
    /// One positive climate payment, before unit weighting or discounts.
    ResourceConsumed {
        player: PlayerId,
        resource: c6_core::ResourceKind,
        amount: i32,
    },
    ResourceDiscovered {
        player: PlayerId,
        plot: PlotId,
        resource: c6_core::ResourceKind,
    },
    ResearchCompleted(ResearchCompletion),
    GovernorChanged {
        player: PlayerId,
        event: crate::governors::GovernorEvent,
    },
    /// War reports from nested influence callbacks without an engine event sink.
    PatronageWar {
        a: PlayerId,
        b: PlayerId,
        declared: bool,
    },
    EraScoreAwarded {
        player: PlayerId,
        points: u32,
        total: u32,
        dedication: Option<c6_rules::Dedication>,
    },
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
    /// First-ring source added or removed by annexation or improvement control.
    PlotSightChanged {
        plot: PlotId,
        owner: PlayerId,
        added: bool,
    },
    /// XP2 changes ownership after removing old sight and before adding new sight.
    PlotOwnerChanged {
        plot: PlotId,
        before: PlayerId,
        after: PlayerId,
    },
    SharedSightChanged {
        donor: PlayerId,
        viewer: PlayerId,
        added: bool,
    },
    SightChanged {
        owner: PlayerId,
    },
    UnitSpawned {
        id: UnitId,
        tribe: Option<c6_core::TribeId>,
        owner: PlayerId,
        plot: PlotId,
    },
    UnitMoved {
        id: UnitId,
        tribe: Option<c6_core::TribeId>,
        scout: bool,
        owner: PlayerId,
        from: PlotId,
        to: PlotId,
    },
    UnitRemoved {
        id: UnitId,
        tribe: Option<c6_core::TribeId>,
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
        before: Option<SightDistrict>,
    },
    SpyPlaced {
        owner: PlayerId,
        index: u16,
        from: Option<PlotId>,
        to: Option<PlotId>,
    },
    SightImprovementChanged {
        plot: PlotId,
        before: SightImprovement,
        after: SightImprovement,
        /// Actual construction publishes to explored fog. Temporary
        /// restoration during city replacement is a sight-only change.
        constructed: bool,
    },
    /// Terrain or features changed the height of a sight ray.
    SightGeometryChanged {
        plot: PlotId,
        before: SightTerrain,
    },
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
    MeteorClaimed {
        player: PlayerId,
        plot: PlotId,
    },
    CityPlot(CityPlotReport),
    CityPopulation(CityPopulationReport),
    CityReligion(CityReligionReport),
    CityGrowth(GrowthReport),
    CityLosingLoyalty {
        player: PlayerId,
        city: CityId,
    },
    WonderNotice(WonderReport),
    Builder(BuilderReport),
    VillageReward(VillageReward),
    VillageClaimed {
        player: PlayerId,
        plot: PlotId,
    },
    ArchaeologyChanged,
    QuestsChanged,
}

/// Batch-level gates for sight, routes, luxury distribution and command reports.
/// Spatial and arrival consumers advance directly through the delta stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtyMask(u32);

impl DirtyMask {
    pub const EMPTY: Self = Self(0);
    pub(crate) const ROUTES: u32 = 1 << 2;
    pub const VISIBILITY: u32 = 1 << 1;
    pub const AMENITIES: u32 = 1 << 3;
    pub const BUILDER: u32 = 1 << 7;
    pub const CITY_PLOT: u32 = 1 << 6;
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
    departed: Vec<(UnitId, PlayerId, c6_core::UnitKind, c6_core::BitMask192)>,
    arrival_cursor: usize,
    first_progress: Option<usize>,
    dirty: DirtyMask,
}

impl DeltaLog {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn push(&mut self, delta: Delta) {
        self.record(delta, true);
    }

    /// The plot changed without requiring all cached paths to be discarded.
    /// Used for village removal (Standard 46, 143617–143677) and roads
    /// whose affected paths have already been invalidated locally.
    pub(crate) fn plot_changed_preserving_paths(&mut self, plot: PlotId) {
        self.record(Delta::PlotChanged { plot }, false);
    }

    #[inline]
    fn record(&mut self, delta: Delta, affects_routes: bool) {
        match delta {
            Delta::Government { .. }
            | Delta::ResearchBoosted { .. }
            | Delta::EnterpriseOpportunity { .. }
            | Delta::ResourceDiscovered { .. }
            | Delta::ResourceConsumed { .. }
            | Delta::ResearchCompleted(_)
            | Delta::EraScoreAwarded { .. }
            | Delta::GovernorChanged { .. }
            | Delta::TradingPostCreated(_)
            | Delta::PatronageWar { .. } => {
                self.first_progress.get_or_insert(self.entries.len());
            }
            Delta::Builder(_) => self.dirty.set(DirtyMask::BUILDER),
            Delta::CityPlot(_)
            | Delta::CityPopulation(_)
            | Delta::CityReligion(_)
            | Delta::CityLosingLoyalty { .. }
            | Delta::CityGrowth(_)
            | Delta::WonderNotice(_) => self.dirty.set(DirtyMask::CITY_PLOT),
            Delta::MeteorClaimed { .. }
            | Delta::CampCleared { .. }
            | Delta::VillageReward(_)
            | Delta::VillageClaimed { .. } => self.dirty.set(DirtyMask::SITE_REWARD),
            Delta::OrderChanged { .. }
            | Delta::ArchaeologyChanged
            | Delta::CaptureDecisionChanged { .. }
            | Delta::MapSurveyed { .. }
            | Delta::FogUpdated { .. }
            | Delta::EraTransitionScheduled
            | Delta::TurnChanged
            | Delta::PhaseChanged
            | Delta::GameplayRngAccessed
            | Delta::IntelligenceChanged
            | Delta::MapRngAccessed
            | Delta::PolicyRngAccessed
            | Delta::RaidCooldownChanged { .. }
            | Delta::TribeChanged { .. }
            | Delta::RegionsChanged
            | Delta::CampsChanged
            | Delta::CityChanged { .. }
            | Delta::PlayerChanged { .. }
            | Delta::PlayerEliminated { .. }
            | Delta::PlayerAdded { .. }
            | Delta::TradeRoutesChanged
            | Delta::FreeCityResearchChanged
            | Delta::FirstImpressionsInitialized
            | Delta::ResearchTreeChanged
            | Delta::GreatPeopleChanged
            | Delta::FreshWaterChanged
            | Delta::EraChanged
            | Delta::UnitChanged { .. }
            | Delta::DiplomaticOpinionChanged { .. }
            | Delta::QuestsChanged
            | Delta::ClimateChanged
            | Delta::ArmyReportsChanged { .. }
            | Delta::WorksChanged { .. }
            | Delta::ArsenalChanged { .. }
            | Delta::TreasuryChanged { .. }
            | Delta::ReligionChanged { .. }
            | Delta::AgeChanged { .. }
            | Delta::PlayerPoliciesChanged { .. } => {}
            Delta::UnitSpawned { .. }
            | Delta::UnitMoved { .. }
            | Delta::UnitRemoved { .. }
            | Delta::SpyPlaced { .. }
            | Delta::SightOriginChanged { .. }
            | Delta::TribeFounded { .. }
            | Delta::SightImprovementChanged { .. }
            | Delta::SightGeometryChanged { .. }
            | Delta::PlotSightChanged { .. }
            | Delta::PlotOwnerChanged { .. }
            | Delta::AllianceSightChanged { .. }
            | Delta::SharedSightChanged { .. }
            | Delta::SightChanged { .. }
            | Delta::PlayerResearchChanged { .. }
            | Delta::EspionageChanged { .. } => self.dirty.set(DirtyMask::VISIBILITY),
            Delta::CongressChanged => self.dirty.set(DirtyMask::AMENITIES),
            // Shipments, wars and suzerain changes all alter luxury access.
            Delta::DiplomacyChanged { .. }
            | Delta::CityFounded { .. }
            | Delta::CityOwnerChanged { .. }
            | Delta::CityRemoved { .. }
            | Delta::DistrictChanged { .. }
            | Delta::PlotChanged { .. }
            | Delta::FullRebuild => {
                self.dirty.set(DirtyMask::VISIBILITY | DirtyMask::AMENITIES);
                if affects_routes {
                    self.dirty.set(DirtyMask::ROUTES);
                }
            }
            Delta::CityTerritoryChanged { .. } | Delta::CityBuildingsChanged { .. } => {
                self.dirty.set(DirtyMask::VISIBILITY | DirtyMask::AMENITIES);
            }
        }
        self.entries.push(delta);
    }

    pub(crate) fn improvement_change(
        &mut self,
        b: &crate::Board,
        plot: PlotId,
        before: SightImprovement,
    ) {
        let after = SightImprovement::read(b, plot);
        if before != after {
            self.push(Delta::SightImprovementChanged {
                constructed: false,
                plot,
                before,
                after,
            });
        }
    }

    /// Preserve the sequence of border and independent improvement sight
    /// relative to arrivals. Annexing one's own outpost is continuous sight.
    pub(crate) fn plot_sight(&mut self, plot: PlotId, before: [PlayerId; 2], after: [PlayerId; 2]) {
        for (old, new, added) in [(before, after, false), (after, before, true)] {
            if added && before[0] != after[0] {
                self.push(Delta::PlotOwnerChanged {
                    plot,
                    before: before[0],
                    after: after[0],
                });
            }
            for (owner, replacement) in old.into_iter().zip(new) {
                if owner.is_some() && owner != replacement {
                    self.push(Delta::PlotSightChanged { plot, owner, added });
                }
            }
        }
    }

    /// Returns only the entries not yet consumed by `SimRuntime::sync_spatial`
    /// and advances the cursor so every delta is applied at most once.
    #[inline]
    pub fn take_unsynced_spatial(&mut self) -> &[Delta] {
        let start = self.spatial_cursor;
        self.spatial_cursor = self.entries.len();
        &self.entries[start..]
    }

    pub(crate) fn take_progress(&mut self) -> impl Iterator<Item = Delta> + '_ {
        let start = self.first_progress.take().unwrap_or(self.entries.len());
        self.entries[start..].iter().copied().filter(|d| {
            matches!(
                d,
                Delta::Government { .. }
                    | Delta::ResearchBoosted { .. }
                    | Delta::EnterpriseOpportunity { .. }
                    | Delta::ResourceDiscovered { .. }
                    | Delta::ResourceConsumed { .. }
                    | Delta::ResearchCompleted(_)
                    | Delta::EraScoreAwarded { .. }
                    | Delta::GovernorChanged { .. }
                    | Delta::TradingPostCreated(_)
                    | Delta::PatronageWar { .. }
            )
        })
    }

    /// Consume one spawn, ownership transfer or move in command order.
    /// Advance before returning so the caller may append new arrivals
    /// (such as a teleport) while handling this one. Independent of sight
    /// publication and spatial-index synchronization.
    #[inline]
    pub fn next_placement(&mut self) -> Option<Delta> {
        while let Some(&delta) = self.entries.get(self.arrival_cursor) {
            self.arrival_cursor += 1;
            if matches!(
                delta,
                Delta::UnitSpawned { .. }
                    | Delta::UnitMoved { .. }
                    | Delta::SpyPlaced { to: Some(_), .. }
            ) {
                return Some(delta);
            }
        }
        None
    }

    pub fn next_arrival(&mut self) -> Option<(UnitId, PlayerId, PlotId)> {
        while let Some(delta) = self.next_placement() {
            match delta {
                Delta::UnitSpawned {
                    id, owner, plot, ..
                }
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

    /// A displaced source may leave play before sight is published.
    /// Keep just its sight inputs, without widening every delta.
    pub(crate) fn depart(&mut self, u: &crate::Unit) {
        self.departed.push((u.id, u.owner, u.kind, u.promotions));
    }

    pub fn departed_sight(
        &self,
        id: UnitId,
        owner: PlayerId,
    ) -> Option<(c6_core::UnitKind, c6_core::BitMask192)> {
        self.departed
            .iter()
            .find_map(|&(unit, player, kind, promotions)| {
                (unit == id && player == owner).then_some((kind, promotions))
            })
    }

    /// A command can publish several intermediate footprints. Retain all
    /// deltas for spatial, waypoint and settlement consumers.
    #[inline]
    pub fn mark_sight_published(&mut self) {
        self.sight_cursor = self.entries.len();
        self.departed.clear();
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
        self.departed.clear();
        self.arrival_cursor = 0;
        self.first_progress = None;
        self.dirty.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_mask_gates_visibility_amenities_and_reports() {
        let mut log = DeltaLog::new();
        let player = PlayerId::new(0);
        let plot = PlotId::new(2);
        let id = UnitId::new(1);
        log.push(Delta::PlayerChanged { player });
        log.push(Delta::AgeChanged { player });
        log.push(Delta::UnitChanged { id, owner: player });
        assert!(log.dirty().is_empty());
        log.push(Delta::UnitSpawned {
            id,
            owner: player,
            tribe: None,
            plot,
        });
        assert_eq!(log.dirty(), DirtyMask(DirtyMask::VISIBILITY));
        assert_eq!(log.next_arrival(), Some((id, player, plot)));
        assert_eq!(log.take_unsynced_spatial().len(), 4);
        log.push(Delta::CongressChanged);
        log.push(Delta::VillageClaimed { player, plot });
        assert!(log.dirty().has(DirtyMask::VISIBILITY));
        assert!(log.dirty().has(DirtyMask::AMENITIES));
        assert!(log.dirty().has(DirtyMask::SITE_REWARD));
        log.clear();
        assert_eq!(log.dirty(), DirtyMask::EMPTY);
        log.push(Delta::CityPlot(CityPlotReport {
            player,
            city: CityId::new(0),
            plot,
            change: CityPlotChange::Acquired,
        }));
        assert_eq!(log.dirty(), DirtyMask(DirtyMask::CITY_PLOT));
        log.clear();
        log.plot_changed_preserving_paths(plot);
        assert_eq!(log.entries(), &[Delta::PlotChanged { plot }]);
        assert_eq!(
            log.dirty(),
            DirtyMask(DirtyMask::VISIBILITY | DirtyMask::AMENITIES)
        );
        log.push(Delta::PlotChanged { plot });
        assert!(log.dirty().has(DirtyMask::ROUTES));
        log.clear();
        log.push(Delta::FullRebuild);
        assert_eq!(
            log.dirty(),
            DirtyMask(DirtyMask::VISIBILITY | DirtyMask::AMENITIES | DirtyMask::ROUTES)
        );
    }
}
