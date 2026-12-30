//! Trade and diplomatic choices available to the observing player.
use super::PlayerView;
use c6_core::PlayerId;
use c6_sim::{diplomacy, economy};

impl<'a> PlayerView<'a> {
    pub fn victory(&self) -> Option<c6_sim::state::Victory> {
        self.sim.state().victory()
    }

    pub fn luxury_supply(
        &self,
        resource: c6_core::ResourceKind,
    ) -> Option<economy::luxuries::Supply> {
        economy::luxuries::supply(self.rules(), self.sim.state(), self.player, resource)
    }

    pub fn can_declare_war(&self, target: PlayerId) -> bool {
        self.can_declare_war_with_cause(target, c6_sim::state::diplomacy::WarCause::Surprise)
            || self.can_declare_war_with_cause(target, c6_sim::state::diplomacy::WarCause::Formal)
    }
    pub fn can_declare_war_with_cause(
        &self,
        target: PlayerId,
        cause: c6_sim::state::diplomacy::WarCause,
    ) -> bool {
        diplomacy::can_declare_war_with_cause(
            self.rules(),
            self.sim.state(),
            self.actor,
            target,
            cause,
        )
    }
}
