//! Technology preference for independent players. XP2's minor leaders
//! have no static technology or civic preferences. Science victory's
//! list has a non-major disqualifier, leaving the naval strategy.
use c6_core::TechKind;
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Preferences {
    /// None until a settled area is sufficiently explored. A mainland
    /// verdict ends the checks, while an island verdict can be revoked.
    island: Option<bool>,
    naval: bool,
    change_after: u32,
}

impl Preferences {
    pub(super) fn activate(&mut self, v: &PlayerView<'_>) {
        // VictoryStrategy sees the previous activation's island check.
        // Control priority 4 updates preference lists before research (3).
        self.advance(v.turn());
        if self.island != Some(false) {
            if let Some(island) = v.settled_island_status() {
                self.island = Some(island);
            }
        }
    }
    fn advance(&mut self, turn: u32) {
        let naval = self.island == Some(true);
        if turn >= self.change_after && naval != self.naval {
            self.naval = naval;
            // VictoryStrategy::MIN_TIME_IN_STRATEGY is an unscaled timer.
            self.change_after = turn.saturating_add(20);
        }
    }
    pub(super) fn favors(&self, v: &PlayerView<'_>, t: TechKind) -> bool {
        if !self.naval {
            return false;
        }
        let ids = v.stock_ids();
        [
            ids.sailing,
            ids.celestial_navigation,
            ids.shipbuilding,
            ids.cartography,
        ]
        .contains(&t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn naval_strategy_rechecks_after_exactly_twenty_turns_even_after_a_save() {
        let mut state = Preferences::default();
        state.advance(1);
        assert!(!state.naval);
        state.island = Some(true);
        state.advance(2);
        assert!(state.naval);
        state.island = Some(false);
        state.advance(21);
        assert!(state.naval);
        let mut restored: Preferences =
            bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap();
        restored.advance(22);
        assert!(!restored.naval);
    }
}
