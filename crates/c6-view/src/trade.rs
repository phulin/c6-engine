//! Only an observed city may contribute a new trading partner or price.
//! Previously observed destinations can be checked for dispatch without
//! exposing a successor city or refreshed yields through the fog.
use super::*;
use c6_sim::economy::trade;

impl PlayerView<'_> {
    pub fn trade_capacity(&self) -> usize {
        trade::trade_capacity(self.rules, self.state, self.actor)
    }

    pub fn trade_offer(
        &self,
        origin: CityId,
        destination: CityId,
        posts: &[PlotId],
    ) -> Option<trade::Offer> {
        let c = self.state.cities().get(destination)?;
        if !self.player.cities.contains(&origin)
            || c.owner != self.actor && !self.is_visible(c.plot)
        {
            return None;
        }
        trade::offer(self.rules, self.state, origin, destination, posts)
    }

    pub fn observed_trading_post(&self, city: CityId) -> bool {
        self.state.cities().get(city).is_some_and(|c| {
            self.is_visible(c.plot) && c.trading_posts.contains(self.actor.index())
        })
    }

    pub fn idle_trader_origin(&self, trader: UnitId) -> Option<CityId> {
        let u = self.own_unit(trader)?;
        if !self.rules.unit(u.kind).flags.is_trader
            || trade::is_active_trader(self.state, trader)
            || u.movement.is_zero()
        {
            return None;
        }
        self.owned_cities()
            .find_map(|(id, c)| (c.plot == u.plot).then_some(id))
    }

    pub fn can_send_trader_to(
        &self,
        trader: UnitId,
        destination: CityId,
        owner: PlayerId,
        plot: PlotId,
        posts: &[PlotId],
    ) -> bool {
        self.state.cities().get(destination).is_some_and(|c| {
            c.owner == owner
                && c.plot == plot
                && self
                    .remembered_plot(plot)
                    .is_some_and(|m| m.owner() == Some(owner))
        }) && self.idle_trader_origin(trader).is_some_and(|origin| {
            trade::observed_path(self.rules, self.state, origin, destination, posts)
        }) && trade::can_establish_route(self.rules, self.state, self.actor, trader, destination)
            .is_ok()
    }
}
