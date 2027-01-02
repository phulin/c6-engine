//! Private per-player spy roster. Indices stay stable when a spy dies.
use c6_core::{CityId, PlayerId};
use serde::{Deserialize, Serialize};

pub use c6_rules::Mission;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub mission: Mission,
    pub completes: u32,
    /// Highest qualifying payout measured before completion, in whole gold.
    pub siphon: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Station {
    pub city: CityId,
    pub owner: PlayerId,
    pub assignment: Option<Assignment>,
}

/// A detected agent must choose a route before another order. Portable
/// rewards remain identified by the result of the original mission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Escape {
    /// AbortMission already cleared the operation before the partisan roll.
    InterruptedPartisans {
        success: bool,
    },
    FailedMission,
    Applied,
    Gold,
    Tech(c6_core::TechKind),
    Work(crate::state::works::Work),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spy {
    pub arrival: u64,
    /// Damage belongs to the on-map unit. A returning agent gets a fresh unit.
    pub damage: i16,
    /// FinishMoves blocks promotion and travel until this unit's next activation.
    pub moves_spent: bool,
    /// A queued TravelNewCity whose Start never set an end destination.
    pub pending_travel: bool,
    /// Off-map travel follows a location and expected owner across city replacement.
    pub return_plot: Option<c6_core::PlotId>,
    pub citizen: Option<crate::state::intelligence::CitizenId>,
    pub escape: Option<Escape>,
    pub rank: u8,
    #[serde(default)]
    pub promotions: c6_core::BitMask192,
    #[serde(default)]
    pub choices: c6_core::BitMask192,
    /// Proposals made on unit creation before travel restores the spy's XP.
    #[serde(default)]
    pub reserved_choices: c6_core::BitMask192,
    pub station: Option<Station>,
    pub captured_by: Option<PlayerId>,
}

impl Spy {
    /// Off-map spies still occupy capacity but provide no sight, maintenance
    /// cost or home-territory promotion effects.
    pub fn on_map(&self) -> bool {
        self.captured_by.is_none()
            && !self
                .station
                .and_then(|s| s.assignment)
                .is_some_and(|job| job.mission == Mission::Travel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Snapshot of the attacker passed to the defender by the combat signal.
pub struct CombatContact {
    pub damage: i16,
    pub formation: c6_rules::MilitaryFormation,
    pub unit: c6_core::UnitId,
    pub owner: PlayerId,
    pub side: crate::state::PlayerKind,
    pub kind: c6_core::UnitKind,
    pub plot: c6_core::PlotId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Army intelligence. Upgrades leave prior observations unchanged.
pub struct ArmyReport {
    pub damage: i16,
    pub formation: c6_rules::MilitaryFormation,
    pub unit: c6_core::UnitId,
    pub owner: PlayerId,
    pub kind: c6_core::UnitKind,
    /// Last observed location, even after losing sight of this unit.
    pub plot: c6_core::PlotId,
    pub age: u8,
}

/// Frozen UnitProduction rankings. GetBestUnitWith checks the live
/// surplus when a rebellion starts, after the last military assessment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PartisanEquipment {
    pub anti_cavalry: [Option<c6_core::UnitKind>; 4],
    pub ranged: [Option<c6_core::UnitKind>; 4],
}

/// Intelligence belongs to the player and the target city, even if the
/// agent that recruited the sources leaves or dies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Espionage {
    pub(in crate::state) intel: Vec<SpyIntel>,
    pub(in crate::state) missions: Vec<MissionRecord>,
    pub(in crate::state) armies: Vec<ArmyReport>,
    pub(crate) partisans: PartisanEquipment,
    pub(in crate::state) contacts: Vec<CombatContact>,
    pub spies: Vec<Option<Spy>>,
    /// Indefinite off-map records left behind by player destruction.
    /// Only a later captive exchange of the same citizen clears these.
    pub(in crate::state) stranded: Vec<Option<crate::state::intelligence::CitizenId>>,
    pub(in crate::state) sources: Vec<(PlayerId, CityId, u32)>,
}

impl Espionage {
    /// BuildQueue counts both units and the entire off-map list.
    pub fn occupied_slots(&self) -> usize {
        self.spies.iter().flatten().count() + self.stranded.len()
    }

    pub(in crate::state) fn learn(intel: &mut Vec<SpyIntel>, fact: SpyIntel) {
        if let Some(prior) = intel
            .iter_mut()
            .find(|p| p.city == fact.city && p.kind == fact.kind)
        {
            prior.turn = fact.turn;
        } else {
            intel.push(fact);
        }
    }

    pub fn intel(&self) -> &[SpyIntel] {
        &self.intel
    }

    pub fn missions(&self) -> &[MissionRecord] {
        &self.missions
    }

    pub fn contacts(&self) -> &[CombatContact] {
        &self.contacts
    }
    pub fn armies(&self) -> &[ArmyReport] {
        &self.armies
    }

    pub fn sources_until(&self, owner: PlayerId, city: CityId) -> u32 {
        self.sources
            .iter()
            .find_map(|&(who, at, until)| (who == owner && at == city).then_some(until))
            .unwrap_or(0)
    }
    pub fn needs_expiry(&self, turn: u32) -> bool {
        self.sources.iter().any(|&(_, _, until)| until <= turn)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    MustEscape,
    SuccessMustEscape,
    Success,
    Failure,
    Escaped,
    SuccessEscaped,
    SuccessCaptured,
    SuccessKilled,
    Captured,
    Killed,
    Aborted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Loot {
    Gold(i32),
    Boost(c6_core::TechKind),
    Work(crate::state::works::WorkIdentity),
}

/// Owner's snapshot at resolution. A subsequent escape updates this same
/// record, preserving the original target, date and attempted loot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissionRecord {
    /// The target's city component at resolution, even after a reconquest.
    pub ownership_generation: u32,
    pub citizen: Option<crate::state::intelligence::CitizenId>,
    pub mission: Mission,
    pub target: PlayerId,
    pub city: CityId,
    pub plot: c6_core::PlotId,
    pub turn: u32,
    /// One-based experience level, including a pending offensive promotion.
    pub level: u8,
    pub initial: Outcome,
    pub escape: Option<Outcome>,
    pub loot: Option<Loot>,
}

/// Last known fact for a city. The victim learns an attacker’s identity
/// only from an interception, even after a later prisoner exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpyIntel {
    pub turn: u32,
    pub city: CityId,
    pub kind: SpyFact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpyFact {
    /// No perpetrator or agent identity appears in the victim's summary.
    EnemyOperation(Mission),
    FundsLost(i32),
    FundsSiphoned {
        citizen: Option<crate::state::intelligence::CitizenId>,
        amount: i32,
    },
    BoostAcquired {
        citizen: Option<crate::state::intelligence::CitizenId>,
        tech: c6_core::TechKind,
    },
    GovernorDisplaced {
        citizen: Option<crate::state::intelligence::CitizenId>,
        turns: u8,
    },
    BoostStolen(c6_core::TechKind),
    WorkStolen(WorkName),
    GovernorNeutralized {
        governor: c6_rules::GovernorKind,
        turns: u8,
    },
    EnemyCaptured {
        owner: PlayerId,
        mission: Option<Mission>,
    },
    EnemyKilled {
        owner: PlayerId,
        mission: Option<Mission>,
    },
    EnemyEscaped,
    CounterspyAssisted {
        citizen: Option<crate::state::intelligence::CitizenId>,
        mission: Mission,
    },
    Fled {
        citizen: Option<crate::state::intelligence::CitizenId>,
        alliance: bool,
    },
    Diverted {
        citizen: Option<crate::state::intelligence::CitizenId>,
    },
    Aborted {
        citizen: Option<crate::state::intelligence::CitizenId>,
        mission: Mission,
    },
}

/// A heist reveals the name of the work, never its slot or excavation site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkName {
    Authored(c6_rules::works::WorkId),
    Relic(u8),
    Artifact(u8),
}
impl WorkName {
    pub fn of(work: crate::state::works::Work) -> Option<Self> {
        if let Some(a) = work.authorship {
            Some(Self::Authored(a.id))
        } else if let Some(id) = work.relic {
            Some(Self::Relic(id))
        } else {
            work.artifact.map(|a| Self::Artifact(a.kind))
        }
    }
}

use crate::state::GameState;
use c6_core::{DistrictId, PlotId};
use c6_rules::DistrictRole;
pub fn post_plot(state: &GameState, at: Station) -> Option<PlotId> {
    let city = state.cities().get(at.city)?;
    if city.owner != at.owner {
        return None;
    }
    let mission = at.assignment.map(|job| job.mission);
    let site = match mission {
        Some(Mission::Travel) => return None,
        Some(Mission::GuardDistrict(id)) => Some(id),
        Some(m) if target_role(m).is_some() => Some(mission_site(state, at.city, m)?),
        Some(_) => None,
        None => None,
    };
    match site {
        Some(id) => state
            .districts()
            .get(id)
            .filter(|d| d.city == at.city)
            .map(|d| d.plot),
        None => Some(city.plot),
    }
}

pub fn mission_site(state: &GameState, city: CityId, mission: Mission) -> Option<DistrictId> {
    let rules = state.rules();
    let role = target_role(mission)?;
    state
        .cities()
        .get(city)?
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .find(|d| rules.district(d.kind).role == role)
        .map(|d| d.id)
}

pub fn target_role(mission: Mission) -> Option<DistrictRole> {
    Some(match mission {
        Mission::RecruitPartisans => DistrictRole::Neighborhood,
        Mission::BreachDam => DistrictRole::Dam,
        Mission::DisruptRocketry => DistrictRole::Spaceport,
        Mission::SabotageProduction => DistrictRole::IndustrialZone,
        Mission::StealTechBoost => DistrictRole::Campus,
        Mission::SiphonFunds => DistrictRole::CommercialHub,
        Mission::GreatWorkHeist => DistrictRole::TheaterSquare,
        _ => return None,
    })
}
