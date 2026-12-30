use super::*;

impl PlayerView<'_> {
    pub fn barbarian_clans(&self) -> bool {
        self.sim.state().clan_claim_counter().is_some()
    }

    /// Available only for an owned combatant able to disperse the clan.
    pub fn clan_options(&self, unit: UnitId) -> Option<c6_sim::world::ClanOptions> {
        c6_sim::world::clan_options(self.rules(), self.sim.state(), self.actor, unit)
    }
}
