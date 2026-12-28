//! Distinguish operation queue state from waiting for a new order.
use crate::Unit;
use c6_core::PlotId;
use serde::{Deserialize, Serialize};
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
            | HeldHeal
            | HeldAlert
            | AlertSentry => true,
            Fortify => self.fortified_turns >= Self::MAX_FORTIFY_TURNS,
            _ => false,
        }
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
    pub fn matches(self, item: crate::ProductionItem) -> bool {
        use crate::ProductionItem as Item;
        match (self, item) {
            (Self::Building { kind, .. }, Item::Building(k) | Item::RepairBuilding(k)) => kind == k,
            (Self::Wonder { kind, .. }, Item::Wonder { kind: k, .. }) => kind == k,
            _ => false,
        }
    }
}
