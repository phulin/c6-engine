//! Only an observed city may contribute a new trading partner or price.
//! Previously observed destinations can be checked for dispatch without
//! exposing a successor city or refreshed yields through the fog.
use super::*;
use c6_sim::economy::trade;

impl<'a> PlayerView<'a> {
    /// Shared by every quote of this player until the state changes.
    pub fn trade_search(&self) -> trade::Search<'a> {
        trade::Search::new(self.sim.state(), self.actor)
    }

    pub fn trade_capacity(&self) -> usize {
        trade::trade_capacity(self.sim.state(), self.actor)
    }

    /// Return trade targets in the order their districts are observed.
    pub fn trade_targets(&self) -> impl Iterator<Item = (CityId, PlayerId, PlotId, u32)> {
        let s = self.sim.state();
        let mut targets: Vec<_> = s
            .cities()
            .iter()
            .filter_map(|(id, c)| {
                Some((
                    trade::observed_site(s, self.actor, c)?,
                    (id, c.owner, c.plot, c.ownership_generation),
                ))
            })
            .collect();
        targets.sort_unstable_by_key(|t| t.0);
        targets.into_iter().map(|(_, c)| c)
    }

    pub fn foreign_market(
        &self,
        origin: CityId,
        destination: CityId,
    ) -> Option<trade::ForeignMarket> {
        if !self.player.cities.contains(&origin) {
            return None;
        }
        trade::ForeignMarket::observe(self.sim.state(), origin, destination)
    }

    pub fn npc_market_exists(&self, id: CityId, owner: PlayerId, generation: u32) -> bool {
        self.player.kind != PlayerKind::Major
            && self.sim.state().cities().get(id).is_some_and(|c| {
                c.owner == owner
                    && c.ownership_generation == generation
                    && self.is_discovered(c.plot)
            })
    }
    pub fn npc_post_in_empire(&self, owner: PlayerId) -> bool {
        self.player.kind != PlayerKind::Major
            && self
                .sim
                .state()
                .cities()
                .iter()
                .any(|(_, c)| c.owner == owner && c.trading_posts.contains(self.actor.index()))
    }
    pub fn observed_trading_post(&self, city: CityId) -> bool {
        self.sim.state().cities().get(city).is_some_and(|c| {
            self.is_visible(c.plot) && c.trading_posts.contains(self.actor.index())
        }) || self.player.trading_post_reports.iter().any(|&(id, plot)| {
            city == id
                && !self.is_visible(plot)
                && self
                    .remembered_plot(plot)
                    .is_some_and(|m| m.district_city == Some(id))
        })
    }

    /// Trade recruitment precedes the city and movement checks at dispatch.
    pub fn idle_trader(&self, trader: UnitId) -> bool {
        self.own_unit(trader)
            .is_some_and(|u| self.rules().unit(u.kind).flags.is_trader)
            && !trade::is_active_trader(self.sim.state(), trader)
    }

    pub fn idle_trader_origin(&self, trader: UnitId) -> Option<CityId> {
        let u = self.own_unit(trader)?;
        if !self.idle_trader(trader) || u.movement.is_zero() {
            return None;
        }
        self.owned_cities()
            .find_map(|(id, c)| (c.plot == u.plot).then_some(id))
    }
}

impl PlayerView<'_> {
    pub fn route_resources(
        &self,
        origin: CityId,
        class: c6_rules::ResourceClass,
    ) -> impl Iterator<Item = i32> + '_ {
        trade::route_resources(self.sim.state(), self.actor, origin, class)
    }

    /// The player's own current tourism gains from major trading partners.
    pub fn trade_tourism_q8(&self) -> Vec<i64> {
        progression::culture::trade_tourism_q8(self.sim.state(), self.actor)
    }
}
