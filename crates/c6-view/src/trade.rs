//! Only an observed city may contribute a new trading partner or price.
//! Previously observed destinations can be checked for dispatch without
//! exposing a successor city or refreshed yields through the fog.
use super::*;
use c6_sim::economy::trade;

impl PlayerView<'_> {
    pub fn trade_capacity(&self) -> usize {
        trade::trade_capacity(self.rules(), self.world.state(), self.actor)
    }

    pub fn trade_offer(
        &self,
        origin: CityId,
        destination: CityId,
        posts: &[PlotId],
    ) -> Option<trade::Offer> {
        let c = self.world.state().cities().get(destination)?;
        if !self.player.cities.contains(&origin)
            || c.owner != self.actor && !self.is_visible(c.plot)
        {
            return None;
        }
        trade::offer(self.rules(), self.world.state(), origin, destination, posts)
    }

    /// Targets::Update observes districts and wonders in plot order.
    /// Do not infer a foreign city's center from an outlying district.
    pub fn first_visible_city_site(&self, city: CityId) -> Option<PlotId> {
        let c = self.world.state().cities().get(city)?;
        if c.owner != self.actor && !self.is_visible(c.plot) {
            return None;
        }
        let b = self.world.state().board();
        Some(
            c.territory
                .iter()
                .copied()
                .filter(|&p| {
                    p < c.plot
                        && self.is_visible(p)
                        && (b.district(p).is_some() || b.wonder(p).is_some())
                        && b.city_owner(p) == Some(city)
                })
                .min()
                .unwrap_or(c.plot),
        )
    }

    pub fn foreign_market(
        &self,
        origin: CityId,
        destination: CityId,
    ) -> Option<trade::ForeignMarket> {
        if !self.player.cities.contains(&origin) {
            return None;
        }
        trade::ForeignMarket::observe(self.rules(), self.world.state(), origin, destination)
    }

    pub fn foreign_offer(
        &self,
        market: &trade::ForeignMarket,
        posts: &[PlotId],
    ) -> Option<trade::Offer> {
        market.offer(self.rules(), self.world.state(), self.actor, posts)
    }

    /// Apply a remembered forward path to a known market. Only domestic
    /// partners can be priced directly without a prior visible market.
    pub fn trade_bid(
        &self,
        origin: CityId,
        destination: CityId,
        market: Option<&trade::ForeignMarket>,
        posts: &[PlotId],
        prior: Option<&trade::ObservedItinerary>,
    ) -> Option<trade::Offer> {
        if let Some(market) = market {
            if !market.matches(origin, destination) {
                return None;
            }
            market.offer_with_history(self.rules(), self.world.state(), self.actor, posts, prior)
        } else if self.player.cities.contains(&origin) && self.player.cities.contains(&destination)
        {
            trade::offer_with_history(
                self.rules(),
                self.world.state(),
                origin,
                destination,
                posts,
                prior,
            )
        } else {
            None
        }
    }

    pub fn observed_trading_post(&self, city: CityId) -> bool {
        self.world.state().cities().get(city).is_some_and(|c| {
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
            && !trade::is_active_trader(self.world.state(), trader)
    }

    pub fn idle_trader_origin(&self, trader: UnitId) -> Option<CityId> {
        let u = self.own_unit(trader)?;
        if !self.idle_trader(trader) || u.movement.is_zero() {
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
        self.can_send_trader_via(trader, destination, owner, plot, posts, None)
    }

    pub fn can_send_trader_via(
        &self,
        trader: UnitId,
        destination: CityId,
        owner: PlayerId,
        plot: PlotId,
        posts: &[PlotId],
        prior: Option<&trade::ObservedItinerary>,
    ) -> bool {
        self.world
            .state()
            .cities()
            .get(destination)
            .is_some_and(|c| {
                c.owner == owner
                    && c.plot == plot
                    && self.remembered_plot(plot).is_some_and(|m| {
                        m.owner() == Some(owner) && m.district_city == Some(destination)
                    })
            })
            && self.idle_trader_origin(trader).is_some_and(|origin| {
                prior.is_some_and(|path| {
                    path.matches(self.world.state(), self.actor, origin, destination, plot)
                }) || trade::observed_path(
                    self.rules(),
                    self.world.state(),
                    origin,
                    destination,
                    posts,
                )
            })
            && trade::can_establish_route(
                self.rules(),
                self.world.state(),
                self.actor,
                trader,
                destination,
            )
            .is_ok()
    }
}

impl PlayerView<'_> {
    /// The XP2 card analyzer visits every outgoing route, counting duplicate and unimproved
    /// deposits. Only count those currently visible to the observer.
    pub fn visible_route_resources(
        &self,
        origin: CityId,
        class: c6_rules::ResourceClass,
    ) -> impl Iterator<Item = i32> + '_ {
        self.world
            .state()
            .trade_routes()
            .iter()
            .filter_map(move |(_, route)| {
                if route.owner != self.actor || route.origin != origin {
                    return None;
                }
                let city = self.world.state().cities().get(route.destination)?;
                let mut deposits = 0;
                for &plot in &city.territory {
                    if !self.is_visible(plot)
                        || self.distance(plot, city.plot) > economy::CITY_WORK_RADIUS
                    {
                        continue;
                    }
                    if let Some(m) = self.remembered_plot(plot)
                        && self.world.state().board().city_owner(plot) == Some(route.destination)
                        && m.resource.is_some()
                        && self.rules().resource(m.resource).class == class
                    {
                        deposits += 1;
                    }
                }
                Some(deposits)
            })
    }

    /// City panel pressure from one observed source, including active
    /// trade in either direction. Never sample a remembered foreign city.
    pub fn city_pressure_q8(&self, from: CityId, to: CityId) -> Option<(c6_core::ReligionId, i32)> {
        let target = self.own_city(to)?;
        let source = self.world.state().cities().get(from)?;
        if source.owner != self.actor && !self.is_visible(source.plot) {
            return None;
        }
        progression::religion::city_pressure_q8(self.rules(), self.world.state(), from, target.id)
    }

    /// Current balances and rates against living, contacted majors.
    pub fn international_tourism(&self) -> Vec<progression::culture::InternationalTourism> {
        progression::culture::international_tourism(self.rules(), self.world.state(), self.actor)
    }

    /// Additional percentage points from the player's policies and merchants.
    pub fn extra_trade_route_tourism_modifier(&self) -> i32 {
        progression::culture::extra_trade_route_tourism_modifier(
            self.rules(),
            self.world.state(),
            self.actor,
        )
    }

    /// The player's own current tourism gains from major trading partners.
    pub fn trade_tourism_q8(&self) -> Vec<i64> {
        progression::culture::trade_tourism_q8(self.rules(), self.world.state(), self.actor)
    }
}
