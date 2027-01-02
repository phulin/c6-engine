//! A unit has one operation and a separate activity, such as sleep or sentry.
use crate::state::{ProductionItem, Unit};
use c6_core::{PlotId, UnitKind};
use serde::{Deserialize, Serialize};

/// Inserting at zero prepends. Both indexed operations append past the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueuePlacement {
    Exclusive,
    Append,
    Insert(usize),
    Replace(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    #[default]
    Awake,
    Skip,
    Sleep,
    Sentry,
    /// The current activity survives an upgrade even when the order does not.
    Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveMode {
    Ordinary,
    AvoidDanger,
    Attack,
    Projected {
        known_only: bool,
        avoid_land_danger: bool,
        avoid_hostile: bool,
    },
    Explore {
        ignore_future_blockers: bool,
    },
}

impl MoveMode {
    pub(crate) fn avoids_capture(self) -> bool {
        matches!(
            self,
            Self::AvoidDanger
                | Self::Projected {
                    avoid_land_danger: true,
                    ..
                }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitOperation {
    MoveTo {
        destination: PlotId,
        mode: MoveMode,
    },
    Fortify,
    Heal,
    Explore,
    Alert,
    RestRepair,
    RangeAttack {
        plot: PlotId,
    },
    AirAttack {
        plot: PlotId,
        resume_patrol: bool,
    },
    Strike {
        device: c6_rules::Device,
        plot: PlotId,
    },
    MoveToUnit {
        target: c6_core::UnitId,
    },
    WaitFor {
        target: c6_core::UnitId,
    },
    Teleport,
    Sleep,
    Skip,
    Swap {
        avoid_danger: bool,
        to: PlotId,
    },
    FoundCity,
    EstablishTradeRoute {
        destination: c6_core::CityId,
    },
    Improve {
        improvement: c6_core::ImprovementKind,
        plot: Option<PlotId>,
    },
    Build(crate::BuilderAction),
    BuildRoute,
    RepairRoute,
    BuildTunnel {
        mountain: PlotId,
    },
    PerformConcert {
        target: PlotId,
    },
    ExtractArtifact,
    CreatePark {
        north: PlotId,
    },
    Pillage,
    PillageRoute,
    CoastalRaid {
        plot: PlotId,
    },
    RaidClan,
    DisperseClan,
    SpreadReligion,
    ConvertBarbarians,
    ReligiousHeal,
    LaunchInquisition,
    Evangelize,
    RemoveHeresy,
    ActivateProphet,
    Rebase(crate::state::air::Base),
    Patrol(PlotId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    Pending(UnitOperation),
    Active(UnitOperation),
    Held(UnitOperation),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitOrders {
    pub activity: Activity,
    pub operation: Option<Operation>,
}

impl UnitOrders {
    pub const IDLE: Self = Self {
        activity: Activity::Awake,
        operation: None,
    };
    pub const OPERATING: Self = Self {
        activity: Activity::Operation,
        operation: None,
    };
    pub const SKIP: Self = Self {
        activity: Activity::Skip,
        operation: None,
    };
    pub const SLEEP: Self = Self {
        activity: Activity::Sleep,
        operation: None,
    };
    pub const SENTRY: Self = Self {
        activity: Activity::Sentry,
        operation: None,
    };
    pub const ALERT_SENTRY: Self = Self {
        activity: Activity::Sentry,
        operation: Some(Operation::Active(UnitOperation::Alert)),
    };

    pub const fn active(kind: UnitOperation) -> Self {
        Self {
            activity: match kind {
                UnitOperation::MoveTo { .. }
                | UnitOperation::Fortify
                | UnitOperation::EstablishTradeRoute { .. } => Activity::Operation,
                _ => Activity::Awake,
            },
            operation: Some(Operation::Active(kind)),
        }
    }
    pub const fn pending(kind: UnitOperation) -> Self {
        Self {
            activity: Activity::Awake,
            operation: Some(Operation::Pending(kind)),
        }
    }
    pub const fn held(kind: UnitOperation) -> Self {
        Self {
            activity: Activity::Awake,
            operation: Some(Operation::Held(kind)),
        }
    }

    /// A direct queue clear skips Manager::Deactivate, as does copying
    /// the current activity to an upgraded unit.
    pub fn without_operation(self) -> Self {
        if matches!(self.operation, Some(Operation::Held(_))) {
            return Self::SKIP;
        }
        Self {
            activity: self.activity,
            operation: None,
        }
    }

    pub fn kind(self) -> Option<UnitOperation> {
        match self.operation? {
            Operation::Pending(k) | Operation::Held(k) | Operation::Active(k) => Some(k),
        }
    }
}

impl Unit {
    pub const MAX_FORTIFY_TURNS: u8 = 2;
    pub(crate) fn avoids_capture(&self) -> bool {
        matches!(self.orders.kind(), Some(UnitOperation::MoveTo {mode,..}) if mode.avoids_capture())
    }

    pub fn is_on_alert(&self) -> bool {
        self.orders.kind() == Some(UnitOperation::Alert)
    }
    pub fn has_pending_operation(&self) -> bool {
        self.orders.operation.is_some()
    }
    pub fn is_waiting(&self) -> bool {
        if matches!(
            self.orders.activity,
            Activity::Sleep | Activity::Skip | Activity::Sentry
        ) {
            return true;
        }
        match self.orders.operation {
            Some(Operation::Held(UnitOperation::Alert | UnitOperation::Heal)) => {
                self.movement.is_zero()
            }
            Some(Operation::Held(_)) => true,
            _ => false,
        }
    }
}

impl ProductionItem {
    pub fn unit(self) -> Option<UnitKind> {
        match self {
            Self::Unit(k) | Self::Formation { kind: k, .. } => Some(k),
            _ => None,
        }
    }
    pub fn rank(self) -> c6_rules::MilitaryFormation {
        match self {
            Self::Formation { rank, .. } => rank,
            _ => c6_rules::MilitaryFormation::Single,
        }
    }
    /// All ranks of the same unit draw from one production account.
    pub fn shares_progress(self, other: Self) -> bool {
        self == other || self.unit().is_some_and(|k| other.unit() == Some(k))
    }
}

/// The definition last completed by the queue. XP2 stores its type hash
/// without the plot, formation rank or distinction between build and repair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreviousProduction {
    Unit(c6_core::UnitKind),
    Building(c6_core::BuildingKind),
    District(c6_core::DistrictKind),
    Wonder(c6_core::WonderKind),
    Project(c6_core::ProjectKind),
}

impl PreviousProduction {
    pub fn from_item(
        state: &crate::state::GameState,
        item: crate::state::ProductionItem,
    ) -> Option<Self> {
        use crate::state::ProductionItem as Item;
        Some(match item {
            Item::Unit(kind) | Item::Formation { kind, .. } => Self::Unit(kind),
            Item::Building(kind) | Item::RepairBuilding(kind) => Self::Building(kind),
            Item::District { kind, .. } => Self::District(kind),
            Item::RepairDistrict(id) => Self::District(state.districts().get(id)?.kind),
            Item::Wonder { kind, .. } => Self::Wonder(kind),
            Item::Project(kind) => Self::Project(kind),
        })
    }
}

/// A location on the build operation is distinct from the plot already
/// reserved by a building. A locationless wonder selects a plot at the front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstructionRequest {
    Building {
        kind: c6_core::BuildingKind,
        plot: PlotId,
    },
    Wonder {
        kind: c6_core::WonderKind,
        plot: Option<PlotId>,
    },
}

impl ConstructionRequest {
    pub fn matches(self, item: crate::state::ProductionItem) -> bool {
        use crate::state::ProductionItem as Item;
        match (self, item) {
            (Self::Building { kind, .. }, Item::Building(k) | Item::RepairBuilding(k)) => kind == k,
            (Self::Wonder { kind, .. }, Item::Wonder { kind: k, .. }) => kind == k,
            _ => false,
        }
    }
}
