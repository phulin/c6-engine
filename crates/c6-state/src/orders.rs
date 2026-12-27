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
    HeldExplore,
    RestRepair,
    HeldRestRepair,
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
            MoveTo { .. }
            | HeldMoveTo { .. }
            | HeldFortify
            | HeldHeal
            | AutomateExploration
            | HeldExplore
            | RestRepair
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
            | Sleep
            | HeldExplore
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
