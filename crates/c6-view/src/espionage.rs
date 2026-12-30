//! Private orders for the active player's spies.
use crate::PlayerView;
use c6_core::{CityId, DistrictId, DistrictKind, PlayerId, PromotionKind};
use c6_sim::espionage::{self, MissionBriefing, TravelTime};
use c6_sim::state::{City, PlayerKind, intelligence::CitizenId};

use c6_sim::state::{Phase, espionage::Mission};
use c6_sim::{Command, espionage::Order};

impl PlayerView<'_> {
    pub fn spy_escape_routes(&self, spy: u16) -> impl Iterator<Item = c6_core::DistrictKind> + '_ {
        c6_sim::espionage::escape_routes(self.rules(), self.world.state(), self.actor, spy)
            .filter(move |&route| self.can_order_spy(Order::Escape { spy, route }))
    }

    pub fn can_order_spy(&self, order: Order) -> bool {
        if let Some(sim) = self.simulator {
            return sim.validate(self.actor, &Command::Espionage(order)).is_ok();
        }
        // Detached views have the same turn and decision barriers as prepare.
        self.world.phase() != Phase::Finished
            && self.actor == self.world.active_player()
            && self.player.alive
            && self.world.pending_capture().is_none()
            && self.world.congress().pending(self.actor).next().is_none()
            && c6_sim::espionage::validate(self.rules(), self.world.state(), self.actor, order)
                .is_ok()
    }
}
