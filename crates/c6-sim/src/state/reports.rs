//! Saved observations and ordered command reports.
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
    pub fn read(b: &crate::state::Board, p: PlotId) -> Self {
        Self {
            kind: b.improvement(p).unwrap_or(c6_core::ImprovementKind::NONE),
            pillaged: b.is_improvement_pillaged(p),
            camp: b.has_camp(p),
            goody: b.has_goody(p),
        }
    }

    pub fn remember(self, m: &mut crate::state::RememberedPlot) {
        m.improvement = self.kind;
        m.improvement_pillaged = self.pillaged;
        m.navigation &= !crate::state::RememberedPlot::BARBARIAN_CAMP;
        if self.camp {
            m.navigation |= crate::state::RememberedPlot::BARBARIAN_CAMP;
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
    pub fn read(b: &crate::state::Board, p: PlotId) -> Self {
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

impl From<&crate::state::District> for SightDistrict {
    fn from(d: &crate::state::District) -> Self {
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
    pub member: crate::state::UnitInstance,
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
pub enum Report {
    TradingPostCreated(TradingPostReport),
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
        event: crate::state::governors::GovernorEvent,
    },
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
}

#[derive(Clone, Debug, Default)]
pub struct Reports {
    pub progress: Vec<Report>,
    pub cities: Vec<Report>,
    pub sites: Vec<Report>,
    pub eliminated: Vec<PlayerId>,
}
impl Reports {
    pub fn clear(&mut self) {
        self.progress.clear();
        self.cities.clear();
        self.sites.clear();
        self.eliminated.clear();
    }
}
