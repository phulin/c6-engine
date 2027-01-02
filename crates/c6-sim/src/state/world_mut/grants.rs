use super::{GameState, WorldMut};
use c6_core::UnitId;
use c6_rules::training::TrainingFlags;
use serde::{Deserialize, Serialize};

/// Direct XP modifiers and permanent ability grants have separate lifetime
/// rules. Only abilities transfer unchanged on upgrade or from a reinforcement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitGrants {
    /// A modifier attached to this ship, separate from inheritable abilities.
    pub sea_movement: i32,
    pub(crate) embarked_after_finish: bool,
    pub(crate) move_issued_this_turn: bool,
    pub religious_shores: bool,
    pub(crate) retained_guidance: bool,
    // UnitInEnemyTerritory only listens for UnitMoved. SetEmbarked
    // clamps movement before that signal reaches the Berserker.
    pub(crate) hostile_entry: bool,
    pub(crate) previous_hostile_entry: bool,
    pub experience_percent: i32,
    pub training: TrainingFlags,
    pub stored_promotions: u8,
    pub deferred_charges: u8,
    pub ignore_resource_maintenance: bool,
    /// RangedAttackInto suspends stealth until this owner's next activation.
    pub concealment_forfeited: bool,
}
impl GameState {
    pub fn unit_name(&self, id: UnitId) -> Option<&str> {
        let owner = self.units().get(id)?.owner;
        self.players()
            .get(owner)?
            .tourism
            .bands
            .iter()
            .find(|b| b.unit == id)
            .map(|b| b.name.as_str())
    }
    #[inline]
    pub fn unit_grants(&self, id: UnitId) -> UnitGrants {
        self.unit_grants
            .get(id.index())
            .copied()
            .unwrap_or_default()
    }
}
impl WorldMut<'_> {
    // AdjustUnitIgnoreShores writes a boolean. Detaching any one of
    // Gitarja's religious units clears it on the entire current roster,
    // even when another source survives (Windows 55, T392).
    pub(super) fn religious_shores(&mut self, unit: &crate::state::Unit, attach: bool) {
        let Some(p) = self.state.players.get(unit.owner) else {
            return;
        };
        if p.leader != Some(c6_rules::Leader::Gitarja) {
            return;
        }
        if self.rules().unit(unit.kind).religious_strength > 0 {
            for id in p.units.clone() {
                if let Some(g) = self.grants(id) {
                    g.religious_shores = attach;
                }
            }
        } else if attach
            && p.units
                .iter()
                .filter_map(|&id| self.state.units.get(id))
                .any(|u| self.rules().unit(u.kind).religious_strength > 0)
        {
            self.grants(unit.id).unwrap().religious_shores = true;
        }
    }

    pub(super) fn clear_unit_grants(&mut self, id: UnitId, owner: c6_core::PlayerId) {
        if let Some(grants) = self.state.unit_grants.get_mut(id.index()) {
            if std::mem::take(grants)
                .training
                .has(c6_rules::training::Training::GuruGuidance)
            {
                self.state.guidance_changed(owner, false);
            }
        }
    }
}
