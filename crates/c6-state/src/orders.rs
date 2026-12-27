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
}

impl Unit {
    pub const MAX_FORTIFY_TURNS: u8 = 2;

    pub fn has_pending_operation(&self) -> bool {
        use StandingOrder::*;
        match self.standing_order {
            MoveTo { .. } | HeldMoveTo { .. } | HeldFortify | HeldHeal | FortifyUntilHealed => true,
            Fortify => self.fortified_turns < Self::MAX_FORTIFY_TURNS,
            _ => false,
        }
    }

    pub fn is_waiting(&self) -> bool {
        use StandingOrder::*;
        match self.standing_order {
            Skip | Sleep | HeldMoveTo { .. } | HeldFortify | HeldHeal => true,
            Fortify => self.fortified_turns >= Self::MAX_FORTIFY_TURNS,
            _ => false,
        }
    }
}
