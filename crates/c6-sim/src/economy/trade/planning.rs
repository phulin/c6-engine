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
    survey: crate::modifiers::TradeDestination,
    terms: income::Potential,
    received: income::Receipt,
}

impl ForeignMarket {
    pub fn observe(
        rules: &CompiledRules,
        state: &GameState,
        origin: CityId,
        destination: CityId,
    ) -> Option<Self> {
        let orig = state.cities().get(origin)?;
        let dest = state.cities().get(destination)?;
        (orig.owner != dest.owner
            && state
                .players()
                .get(orig.owner)?
                .visible
                .contains(dest.plot.index()))
        .then(|| {
            let survey = crate::modifiers::TradeDestination::observe(rules, state, dest);
            Self {
                actor: orig.owner,
                survey,
                origin,
                destination,
                plot: dest.plot,
                terms: income::potential(rules, state, orig, dest, true),
                received: income::Receipt::observe(rules, state, orig, dest, false),
            }
        })
    }

    pub fn quote(&self, search: &mut Search<'_>) -> Option<Offer> {
        let (rules, state, player) = (search.rules(), search.state(), search.player());
        let actor = player.id;
        if actor != self.actor
            || !player.cities.contains(&self.origin)
            || player.cities.contains(&self.destination)
            || state.is_at_war(actor, self.received.owner)
        {
            return None;
        }
        if player.visible.contains(self.plot.index()) {
            let dest = state.cities().get(self.destination)?;
            if dest.plot != self.plot || dest.owner != self.received.owner {
                return None;
            }
            return quote(search, self.origin, self.destination);
        }
        let memory = player.remembered.get(self.plot.index())?;
        if memory.district_city != Some(self.destination)
            || memory.owner() != Some(self.received.owner)
        {
            return None;
        }
        let orig = state.cities().get(self.origin)?;
        let terms = self
            .terms
            .reprice(rules, state, orig, self.received.owner, self.survey);
        price(
            search,
            orig,
            self.destination,
            self.plot,
            terms,
            self.received,
        )
    }
}

impl Search<'_> {
    /// In fog only a matching observed market can be priced.
    pub fn bid(
        &mut self,
        origin: CityId,
        destination: CityId,
        market: Option<&ForeignMarket>,
    ) -> Option<Offer> {
        if let Some(m) = market {
            if (m.origin, m.destination) != (origin, destination) {
                return None;
            }
            return m.quote(self);
        }
        let dest = self.state().cities().get(destination)?;
        if dest.owner != self.player().id && !self.player().visible.contains(dest.plot.index()) {
            return None;
        }
        quote(self, origin, destination)
    }

    /// Dispatch requires a current record as well as a legal live route.
    pub fn can_send(
        &mut self,
        trader: c6_core::UnitId,
        destination: CityId,
        owner: PlayerId,
        plot: PlotId,
    ) -> bool {
        self.state()
            .cities()
            .get(destination)
            .is_some_and(|c| c.owner == owner && c.plot == plot)
            && self.player().discovered.contains(plot.index())
            && self
                .player()
                .remembered
                .get(plot.index())
                .is_some_and(|m| m.owner() == Some(owner) && m.district_city == Some(destination))
            && self.can_establish(trader, destination)
    }
}

fn price(
    search: &mut Search<'_>,
    orig: &crate::state::City,
    destination: CityId,
    plot: PlotId,
    terms: income::Potential,
    received: income::Receipt,
) -> Option<Offer> {
    let (rules, state, player) = (search.rules(), search.state(), search.player());
    // Even a cached quote must pass the same dispatch gate. A forecast
    // additionally requires a surveyed destination for non-majors.
    if !path::endpoints_revealed(player, orig.plot, plot)
        || !player.discovered.contains(plot.index())
    {
        return None;
    }
    let route = search.route(orig.id, destination, plot).ok()?;
    let established = matches!(route, path::Itinerary::Forward(_));
    let path = route.plots();
    let connected_by_road = orig.owner == received.owner
        && established
        && path
            .iter()
            .all(|&p| state.board().route_tier(p) != c6_core::RouteTier::None);
    let (forecast_q8, dispatched_q8, bonus) =
        terms.origin(rules, state, orig, received.owner, &path);
    Some(Offer {
        forecast_q8,
        dispatched_q8,
        received_q8: received.price(rules, state, orig, bonus),
        connected_by_road,
    })
}

pub fn offer(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
) -> Option<Offer> {
    let actor = state.cities().get(origin)?.owner;
    quote(&mut Search::new(rules, state, actor), origin, destination)
}

/// The origin must belong to the player conducting the search.
fn quote(search: &mut Search<'_>, origin: CityId, destination: CityId) -> Option<Offer> {
    if origin == destination {
        return None;
    }
    let (rules, state) = (search.rules(), search.state());
    let orig = state.cities().get(origin)?;
    let dest = state.cities().get(destination)?;
    if orig.owner != search.player().id {
        return None;
    }
    price(
        search,
        orig,
        destination,
        dest.plot,
        income::potential(rules, state, orig, dest, false),
        income::Receipt::observe(rules, state, orig, dest, false),
    )
}
