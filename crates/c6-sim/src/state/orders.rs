//! Distinguish operation queue state from waiting for a new order.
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
pub enum StandingOrder {
    #[default]
    None,
    Skip,
    Sleep,
    Fortify,
    FortifyUntilHealed,
    MoveTo {
        destination: PlotId,
        allow_attack: bool,
    },
    AutomateExploration,
    /// An operation first issued with no movement starts in HOLD.
    HeldMoveTo {
        destination: PlotId,
        allow_attack: bool,
    },
    HeldFortify,
    HeldHeal,
    Alert,
    HeldAlert,
    /// Reaching full fortification and entering sentry are separate
    /// updates for Alert. Both still leave the operation on the queue.
    AlertSentry,
    /// A replacement can inherit sentry activity without inheriting
    /// either the operation or its predecessor's defense counter.
    Sentry,
    HeldExplore,
    RestRepair,
    HeldRestRepair,
    /// A ranged operation stores the plot, never a defender identity.
    HeldRangeAttack {
        plot: PlotId,
    },
    HeldAirAttack {
        plot: PlotId,
        /// AirAttack::Update restores the activity saved at insertion.
        resume_patrol: bool,
    },
    HeldStrike {
        device: c6_rules::Device,
        plot: PlotId,
    },
    HeldMoveToUnit {
        target: c6_core::UnitId,
    },
    HeldWaitFor {
        target: c6_core::UnitId,
    },
    /// The destination is hidden until this operation executes.
    Teleport,
    HeldTeleport,
    /// The end of the turn woke the unit but it has not begun fortifying.
    QueuedFortify,
    /// Awake after the round, with a move that has not started yet.
    QueuedMoveTo {
        destination: PlotId,
        allow_attack: bool,
    },
}

impl Unit {
    pub const MAX_FORTIFY_TURNS: u8 = 2;

    pub fn is_on_alert(&self) -> bool {
        matches!(
            self.standing_order,
            StandingOrder::Alert | StandingOrder::HeldAlert | StandingOrder::AlertSentry
        )
    }

    pub fn has_pending_operation(&self) -> bool {
        use StandingOrder::*;
        match self.standing_order {
            Teleport
            | MoveTo { .. }
            | HeldMoveTo { .. }
            | HeldFortify
            | QueuedMoveTo { .. }
            | QueuedFortify
            | HeldHeal
            | AutomateExploration
            | HeldExplore
            | RestRepair
            | HeldRangeAttack { .. }
            | HeldAirAttack { .. }
            | HeldStrike { .. }
            | HeldMoveToUnit { .. }
            | HeldWaitFor { .. }
            | HeldTeleport
            | HeldRestRepair
            | FortifyUntilHealed
            | Alert
            | HeldAlert
            | AlertSentry => true,
            Fortify => self.fortified_turns < Self::MAX_FORTIFY_TURNS,
            _ => false,
        }
    }

    pub fn is_waiting(&self) -> bool {
        use StandingOrder::*;
        match self.standing_order {
            Skip
            | Sentry
            | Sleep
            | HeldExplore
            | HeldRangeAttack { .. }
            | HeldAirAttack { .. }
            | HeldStrike { .. }
            | HeldMoveToUnit { .. }
            | HeldWaitFor { .. }
            | HeldTeleport
            | HeldRestRepair
            | HeldMoveTo { .. }
            | HeldFortify
            | AlertSentry => true,
            // The hold expires before the next human automation pass.
            // Restored movement leaves the unstarted request cancelable.
            HeldAlert | HeldHeal => self.movement.is_zero(),
            Fortify => self.fortified_turns >= Self::MAX_FORTIFY_TURNS,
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
