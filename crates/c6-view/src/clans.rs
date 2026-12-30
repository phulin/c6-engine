use super::*;

impl PlayerView<'_> {
    pub fn barbarian_clans(&self) -> bool {
        self.world.state().clan_claim_counter().is_some()
    }

    /// Quotes include the remaining cooldown and affordability at known outposts.
    pub fn clan_offers(&self, camp: PlotId) -> Vec<c6_sim::world::ClanOffer> {
        c6_sim::world::clan_offers(self.rules(), self.world.state(), self.actor, camp)
    }

    /// Available only for an owned combatant able to disperse the clan.
    pub fn clan_options(&self, unit: UnitId) -> Option<c6_sim::world::ClanOptions> {
        c6_sim::world::clan_options(self.rules(), self.world.state(), self.actor, unit)
    }
}
