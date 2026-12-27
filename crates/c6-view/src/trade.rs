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

    /// Final dispatch eligibility. An observed route must also satisfy
    /// MakeTradeRoute's live CanStartRoute check. This returns only the
    /// public operation verdict. Planning and prices use trade_offer.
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

impl PlayerView<'_> {
    /// Market Economy can only value improved resources observed at the
    /// destination of a route from this city. Never inspect a hidden deposit.
    pub fn visible_route_resources(
        &self,
        origin: CityId,
        class: c6_rules::ResourceClass,
    ) -> impl Iterator<Item = i32> + '_ {
        self.state
            .trade_routes()
            .iter()
            .filter_map(move |(_, route)| {
                if route.owner != self.actor || route.origin != origin {
                    return None;
                }
                let city = self.state.cities().get(route.destination)?;
                let mut types = c6_core::BitMask64::EMPTY;
                for &plot in &city.territory {
                    if !self.is_visible(plot)
                        || self.distance(plot, city.plot) > economy::CITY_WORK_RADIUS
                    {
                        continue;
                    }
                    if let Some(m) = self.remembered_plot(plot)
                        && m.improvement.is_some()
                        && !m.improvement_pillaged
                        && m.resource.is_some()
                        && self.rules.resource(m.resource).class == class
                    {
                        types.insert(m.resource.index());
                    }
                }
                Some(types.count() as i32)
            })
    }

    /// The player's own current tourism gains from major trading partners.
    pub fn trade_tourism_q8(&self) -> Vec<i64> {
        progression::culture::trade_tourism_q8(self.rules, self.state, self.actor)
    }
}
