//! Private orders for the active player's spies.
use crate::PlayerView;
use c6_sim::{Command, espionage::Order};

impl PlayerView<'_> {
    pub fn spy_escape_routes(&self, spy: u16) -> impl Iterator<Item = c6_core::DistrictKind> + '_ {
        c6_sim::espionage::escape_routes(self.sim.state(), self.actor, spy)
            .filter(move |&route| self.can_order_spy(Order::Escape { spy, route }))
    }

    pub fn can_order_spy(&self, order: Order) -> bool {
        self.sim
            .validate(self.actor, &Command::Espionage(order))
            .is_ok()
            && c6_sim::espionage::destination_visible(self.sim.state(), self.actor, order)
    }
}
