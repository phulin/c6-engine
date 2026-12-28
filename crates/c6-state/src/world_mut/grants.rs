use super::{Delta, GameState, WorldMut};
use c6_core::{PlayerId, UnitId};
use c6_rules::training::TrainingFlags;
use serde::{Deserialize, Serialize};

/// Direct XP modifiers and permanent ability grants have separate lifetime
/// rules. Only abilities transfer unchanged on upgrade or from a reinforcement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitGrants {
    /// A modifier attached to this ship, separate from inheritable abilities.
    pub sea_movement: i32,
    pub experience_percent: i32,
    pub training: TrainingFlags,
    pub stored_promotions: u8,
    /// A ready promotion is checked only once, even when dismissed.
    pub promotion_checked: bool,
    pub deferred_charges: u8,
    pub ignore_resource_maintenance: bool,
    /// RangedAttackInto suspends stealth until this owner's next activation.
    pub concealment_forfeited: bool,
}
impl UnitGrants {
    pub fn movement(self) -> i32 {
        self.training.movement() + self.sea_movement
    }
}
impl GameState {
    /// The first entry is the current target. Changing movement or orders
    /// can prevent issuing Promote without affecting this notice.
    pub fn promotion_notice(&self, owner: PlayerId) -> impl Iterator<Item = UnitId> + '_ {
        self.promotion_notices
            .iter()
            .filter_map(move |&(p, id)| (p == owner).then_some(id))
    }

    pub fn unit_name(&self, id: UnitId) -> Option<&str> {
        let owner = self.units().get(id)?.owner;
        self.veteran_names
            .iter()
            .find(|(unit, _)| *unit == id)
            .map(|(_, name)| name.as_str())
            .or_else(|| {
                self.players()
                    .get(owner)?
                    .tourism
                    .bands
                    .iter()
                    .find(|b| b.unit == id)
                    .map(|b| b.name.as_str())
            })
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
    pub fn check_promotion_notification(&mut self, id: UnitId) {
        let Some(u) = self.state.units.get(id) else {
            return;
        };
        if !u.can_promote() || self.state.unit_grants(id).promotion_checked {
            return;
        }
        let owner = u.owner;
        self.edit_unit_grants(id, |g| g.promotion_checked = true);
        if self
            .state
            .players
            .get(owner)
            .is_some_and(|p| p.human_difficulty.is_some())
            && !self.state.promotion_notices.contains(&(owner, id))
        {
            self.state.promotion_notices.push((owner, id));
            self.deltas.push(Delta::PlayerChanged { player: owner });
        }
    }

    pub fn dismiss_promotion_notice(&mut self, owner: PlayerId) {
        let notices = &mut self.state.promotion_notices;
        let before = notices.len();
        notices.retain(|&(p, _)| p != owner);
        if notices.len() != before {
            self.deltas.push(Delta::PlayerChanged { player: owner });
        }
    }

    pub(super) fn forget_promotion_notice(&mut self, id: UnitId) {
        let notices = &mut self.state.promotion_notices;
        if let Some(index) = notices.iter().position(|&(_, u)| u == id) {
            let (player, _) = notices.remove(index);
            self.deltas.push(Delta::PlayerChanged { player });
        }
    }

    pub fn name_veteran(&mut self, id: UnitId, name: String) {
        let Some(u) = self.state.units().get(id) else {
            return;
        };
        let owner = u.owner;
        if !name.is_empty() && self.state.unit_name(id).is_none() {
            self.state.veteran_names.push((id, name));
            self.deltas.push(Delta::UnitChanged { id, owner });
        }
    }

    pub fn edit_unit_grants(&mut self, id: UnitId, change: impl FnOnce(&mut UnitGrants)) {
        let Some(unit) = self.state.units().get(id) else {
            return;
        };
        let owner = unit.owner;
        let before = self.state.unit_grants(id);
        let mut next = before;
        change(&mut next);
        if before == next {
            return;
        }
        let grants = &mut self.state.unit_grants;
        if grants.len() <= id.index() {
            grants.resize(id.index() + 1, UnitGrants::default());
        }
        grants[id.index()] = next;
        if before.concealment_forfeited != next.concealment_forfeited {
            // A stationary observer may now see this unit on a known tile.
            self.deltas.push(Delta::SightChanged { owner });
        }
        self.deltas.push(Delta::UnitChanged { id, owner });
    }
    pub(super) fn clear_unit_grants(&mut self, id: UnitId) {
        self.forget_promotion_notice(id);
        self.state.veteran_names.retain(|(unit, _)| *unit != id);
        if let Some(grants) = self.state.unit_grants.get_mut(id.index()) {
            *grants = UnitGrants::default();
        }
    }
}
