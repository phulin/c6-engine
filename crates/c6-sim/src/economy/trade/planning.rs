//! Potential route quotes. CalculateOriginYieldsFromPath takes an existing
//! directed path, or else tests a new one, always over the live map.
//! Only the market itself is limited to what its observer has seen.
use super::*;

/// TradeKnowledge ignores path bonuses when valuing a future Trader.
/// Selecting a route for an existing Trader includes them.
pub struct Offer {
    pub forecast_q8: RouteYieldsQ8,
    pub dispatched_q8: RouteYieldsQ8,
    pub received_q8: RouteYieldsQ8,
    pub connected_by_road: bool,
}

/// The parts of a foreign offer the origin can observe without a path.
/// Keep the observed location with the terms so pricing a later itinerary
/// never consults a city's live location, survival or ownership in fog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ForeignMarket {
    actor: PlayerId,
    origin: CityId,
    destination: CityId,
    plot: PlotId,
    pub(super) resources: crate::modifiers::LocalResources,
    pub(super) specialties: u8,
    pub(super) fixed: c6_core::Yields,
    pub(super) district_gold: i32,
    pub(super) minor_offer: Option<(c6_rules::CityStateCategory, c6_core::Yields)>,
    pub(super) owner: PlayerId,
    received: c6_core::Yields,
    rates: income::Rates,
}

impl ForeignMarket {
    pub fn observe(state: &GameState, origin: CityId, destination: CityId) -> Option<Self> {
        let orig = state.cities().get(origin)?;
        let dest = state.cities().get(destination)?;
        if orig.owner == dest.owner || observed_site(state, orig.owner, dest).is_none() {
            return None;
        }
        let (base, district_gold, minor_offer) = income::destination_terms(state, orig, dest);
        let mut eval = crate::modifiers::Evaluation::for_city(state, orig.id);
        eval.plot = Some(dest.plot);
        Some(Self {
            actor: orig.owner,
            origin,
            destination,
            owner: dest.owner,
            plot: dest.plot,
            resources: crate::modifiers::LocalResources::surveyed(state, dest),
            specialties: crate::modifiers::specialties(state, dest, true),
            fixed: base + income::sent(eval, None, |private| private),
            district_gold,
            minor_offer,
            received: income::route_modifiers(state, dest, orig, c6_rules::Channel::TradeReceived),
            rates: income::Rates::new(state, dest, true),
        })
    }
}

impl Search<'_> {
    /// CityTrade discovers new connections with TestPath even when a
    /// trade graph edge already exists. Valuation prefers a forward edge.
    pub fn minor_bid(
        &mut self,
        origin: CityId,
        destination: CityId,
        owner: PlayerId,
        plot: PlotId,
        discover: bool,
    ) -> Option<Offer> {
        let (state, player) = (self.map.state, self.map.player);
        let dest = state.cities().get(destination)?;
        if player.kind != crate::state::PlayerKind::CityState
            || dest.owner != owner
            || dest.plot != plot
            || !player.discovered.contains(plot.index())
        {
            return None;
        }
        let orig = state.cities().get(origin)?;
        if origin == destination
            || orig.owner != player.id
            || !player.discovered.contains(orig.plot.index())
        {
            return None;
        }
        // TradeKnowledge tests a directed path even if dispatch would
        // reuse the reverse route. A known market survives a failed test.
        let forward = state.trade_itinerary(origin, destination);
        let route = if let Some(path) = forward {
            if discover {
                self.fresh(origin, destination, plot).ok()?;
            }
            path::Itinerary::Forward(path)
        } else {
            match self.fresh(origin, destination, plot) {
                Ok(route) => route,
                Err(_) if !discover => path::Itinerary::Forward(&[]),
                Err(_) => return None,
            }
        };
        Some(offer(state, orig, income::Destination::Live(dest), route))
    }

    pub fn rail_connected(&self, origin: CityId, destination: CityId) -> bool {
        let s = self.map.state;
        [origin, destination]
            .iter()
            .all(|id| self.map.player.cities.contains(id))
            && s.trade_itinerary(origin, destination).is_some_and(|path| {
                !path.is_empty()
                    && path
                        .iter()
                        .all(|&p| s.board().route_tier(p) == c6_core::RouteTier::Railroad)
            })
    }
    pub fn rail_target(&self, origin: CityId, destination: CityId) -> Option<PlotId> {
        let s = self.map.state;
        if ![origin, destination]
            .iter()
            .all(|id| self.map.player.cities.contains(id))
        {
            return None;
        }
        s.trade_itinerary(origin, destination)?
            .iter()
            .copied()
            .find(|&p| s.board().route_tier(p) < c6_core::RouteTier::Railroad)
    }
    /// Never read a foreign city's current state when pricing a remembered market.
    pub fn bid(
        &mut self,
        origin: CityId,
        destination: CityId,
        market: Option<&ForeignMarket>,
    ) -> Option<Offer> {
        // Only TradeKnowledge's minor_bid can consult the live endpoint
        // of a known connection through fog. Other callers need a market.
        if market.is_none() {
            let state = self.map.state;
            observed_site(state, self.map.player.id, state.cities().get(destination)?)?;
        }
        let (state, player) = (self.map.state, self.map.player);
        let orig = state.cities().get(origin)?;
        if origin == destination || orig.owner != player.id {
            return None;
        }
        if let Some(m) = market
            && ((m.actor, m.origin, m.destination) != (player.id, origin, destination)
                || player.cities.contains(&destination)
                || !player.cities.contains(&origin)
                || state.is_at_war(player.id, m.owner))
        {
            return None;
        }
        let (plot, destination_data) = if let Some(m) = market
            && !state
                .cities()
                .get(destination)
                .is_some_and(|dest| observed_site(state, player.id, dest).is_some())
        {
            let memory = player.remembered.get(m.plot.index())?;
            if memory.district_city != Some(destination) || memory.owner() != Some(m.owner) {
                return None;
            }
            (m.plot, income::Destination::Remembered(m))
        } else {
            let dest = state.cities().get(destination)?;
            if market.is_some_and(|m| dest.owner != m.owner || dest.plot != m.plot) {
                return None;
            }
            (dest.plot, income::Destination::Live(dest))
        };
        if !player.discovered.contains(orig.plot.index())
            || !player.discovered.contains(plot.index())
        {
            return None;
        }
        let route = self.route(origin, destination, plot).ok()?;
        Some(offer(state, orig, destination_data, route))
    }

    /// Dispatch requires a current record as well as a legal live route.
    pub fn can_send(
        &mut self,
        trader: c6_core::UnitId,
        destination: CityId,
        owner: PlayerId,
        plot: PlotId,
    ) -> bool {
        self.map
            .state
            .cities()
            .get(destination)
            .is_some_and(|c| c.owner == owner && c.plot == plot)
            && self.map.player.discovered.contains(plot.index())
            && self
                .map
                .player
                .remembered
                .get(plot.index())
                .is_some_and(|m| m.owner() == Some(owner) && m.district_city == Some(destination))
            && self.can_establish(trader, destination)
    }
}

fn offer(
    state: &GameState,
    orig: &crate::state::City,
    destination_data: income::Destination<'_>,
    route: path::Itinerary<'_>,
) -> Offer {
    let established = matches!(route, path::Itinerary::Forward(_));
    let path = route.plots();
    let (forecast_q8, dispatched_q8, bonus) = income::price(state, orig, destination_data, &path);
    let (owner, received, rates) = match destination_data {
        income::Destination::Remembered(m) => (m.owner, m.received, m.rates),
        income::Destination::Live(dest) => (
            dest.owner,
            income::route_modifiers(state, dest, orig, c6_rules::Channel::TradeReceived),
            income::Rates::new(state, dest, orig.owner != dest.owner),
        ),
    };
    let received_q8 = rates.apply(
        received + income::sent_to_partner(state, orig, owner) + bonus,
        0,
    );
    let connected_by_road = orig.owner == owner
        && established
        && !path.is_empty()
        && path
            .iter()
            .all(|&p| state.board().route_tier(p) != c6_core::RouteTier::None);
    Offer {
        forecast_q8,
        dispatched_q8,
        received_q8,
        connected_by_road,
    }
}
