use crate::PlayerView;
use c6_core::PlayerId;
use c6_sim::diplomacy;

impl PlayerView<'_> {
    /// City-state and capital location at loss of suzerainty, in issue order.
    pub fn usurpation_notices(
        &self,
    ) -> impl Iterator<Item = (PlayerId, Option<c6_core::PlotId>)> + '_ {
        self.world.state().usurpation_notices(self.actor)
    }

    /// Price in hundredths of gold, available only to the current suzerain.
    pub fn levy_cost(&self, city_state: PlayerId) -> Option<i64> {
        diplomacy::levy::cost(self.rules(), self.world.state(), self.actor, city_state)
    }

    pub fn can_levy(&self, city_state: PlayerId) -> bool {
        diplomacy::levy::prepare(self.rules(), self.world.state(), self.actor, city_state).is_ok()
    }

    pub fn can_return_levy(&self, city_state: PlayerId) -> bool {
        diplomacy::levy::contract(self.world.state(), self.actor, city_state).is_some()
    }

    /// Remaining provider activations, including this round's if still pending.
    pub fn levy_turns_remaining(&self, city_state: PlayerId) -> Option<u32> {
        let levy = diplomacy::levy::contract(self.world.state(), self.actor, city_state)?;
        let pending = self.world.state().active_player().index() < city_state.index();
        Some(levy.expires.saturating_sub(self.world.state().turn()) + u32::from(pending))
    }
}
