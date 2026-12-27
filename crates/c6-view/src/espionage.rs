//! Private orders for the active player's spies.
use crate::PlayerView;
use c6_core::{CityId, PromotionKind};
use c6_sim::{Command, espionage::Order};
use c6_state::{Phase, espionage::Mission};

impl PlayerView<'_> {
    /// Only city identifiers accepted by the travel handler are exposed.
    pub fn spy_destinations(&self, spy: u16) -> impl Iterator<Item = CityId> + '_ {
        self.state.cities().iter().filter_map(move |(city, _)| {
            self.can_order_spy(Order::Dispatch { spy, city })
                .then_some(city)
        })
    }

    /// Offensive choices name only the operation. District IDs are
    /// offered exclusively for assignments in our own cities.
    pub fn spy_missions(&self, spy: u16) -> impl Iterator<Item = Mission> + '_ {
        use Mission::*;
        let guards = self
            .player
            .espionage
            .spies
            .get(usize::from(spy))
            .and_then(|entry| entry.as_ref()?.station)
            .and_then(|at| self.own_city(at.city))
            .into_iter()
            .flat_map(|city| city.districts.iter().copied().map(GuardDistrict));
        [
            Counterspy,
            GainSources,
            ListeningPost,
            SiphonFunds,
            StealTechBoost,
            SabotageProduction,
            DisruptRocketry,
            FomentUnrest,
            NeutralizeGovernor,
            FabricateScandal,
            GreatWorkHeist,
            BreachDam,
            RecruitPartisans,
        ]
        .into_iter()
        .chain(guards)
        .filter(move |&mission| self.can_order_spy(Order::Operate { spy, mission }))
    }

    pub fn spy_promotions(&self, spy: u16) -> impl Iterator<Item = PromotionKind> + '_ {
        self.rules
            .promotions
            .iter()
            .map(|p| p.kind)
            .filter(move |&promotion| self.can_order_spy(Order::Promote { spy, promotion }))
    }

    pub fn spy_capacity(&self) -> usize {
        c6_sim::espionage::capacity(self.rules, self.state, self.player)
    }

    pub fn spy_escape_routes(&self, spy: u16) -> impl Iterator<Item = c6_core::DistrictKind> + '_ {
        c6_sim::espionage::escape_routes(self.rules, self.state, self.actor, spy)
            .filter(move |&route| self.can_order_spy(Order::Escape { spy, route }))
    }

    pub fn can_order_spy(&self, order: Order) -> bool {
        if let Some(sim) = self.simulator {
            return sim.validate(self.actor, &Command::Espionage(order)).is_ok();
        }
        // Detached views have the same turn and decision barriers as prepare.
        self.state.phase() != Phase::Finished
            && self.actor == self.state.active_player()
            && self.player.alive
            && self.state.pending_capture().is_none()
            && self.state.congress().pending(self.actor).next().is_none()
            && c6_sim::espionage::validate(self.rules, self.state, self.actor, order).is_ok()
    }
}
