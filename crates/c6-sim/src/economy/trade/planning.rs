//! Potential route quotes. CalculateOriginYieldsFromPath takes an existing
//! directed path, or else tests a new one, always over the live map.
//! Only the market itself is limited to what its observer has seen.
use super::*;

/// TradeKnowledge ignores path bonuses when valuing a future Trader.
/// Selecting a route for an existing Trader includes them.
pub struct Offer {
    pub forecast: c6_core::Yields,
    pub dispatched: c6_core::Yields,
    pub dispatched_gold_q8: i32,
    pub forecast_q8: RouteYieldsQ8,
    pub dispatched_q8: RouteYieldsQ8,
    pub received_q8: RouteYieldsQ8,
    pub received: c6_core::Yields,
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
    survey: Option<crate::modifiers::TradeDestination>,
    terms: income::Potential,
    received: income::Receipt,
}

impl ForeignMarket {
    pub fn matches(&self, origin: CityId, destination: CityId) -> bool {
        self.origin == origin && self.destination == destination
    }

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
                survey: Some(survey),
                origin,
                destination,
                plot: dest.plot,
                terms: {
                    let mut terms = income::potential(rules, state, orig, dest);
                    terms.split_sender(rules, state, orig, dest.owner, survey);
                    terms
                },
                received: income::Receipt::observe(rules, state, orig, dest, false),
            }
        })
    }

    pub fn offer(
        &self,
        rules: &CompiledRules,
        state: &GameState,
        actor: PlayerId,
    ) -> Option<Offer> {
        state.players().get(actor)?;
        self.quote(&mut Search::new(rules, state, actor))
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
        let mut quote = *self;
        let orig = state.cities().get(self.origin)?;
        quote
            .terms
            .reprice(rules, state, orig, self.received.owner, self.survey?);
        quote.price(search, true)
    }

    fn price(&self, search: &mut Search<'_>, international: bool) -> Option<Offer> {
        let (rules, state, player) = (search.rules(), search.state(), search.player());
        let orig = state.cities().get(self.origin)?;
        // Even a cached quote must pass the same dispatch gate. A forecast
        // additionally requires a surveyed destination for non-majors.
        if !path::endpoints_revealed(player, orig.plot, self.plot)
            || !player.discovered.contains(self.plot.index())
        {
            return None;
        }
        let route = search
            .route(self.origin, self.destination, self.plot)
            .ok()?;
        let established = matches!(route, path::Itinerary::Forward(_));
        let path = route.plots();
        let connected_by_road = !international
            && established
            && path
                .iter()
                .all(|&p| state.board().route_tier(p) != c6_core::RouteTier::None);
        let sent = self.terms.origin(rules, state, orig, international, &path);
        let forecast = self.terms.forecast(rules, state, orig, international);
        let received = self
            .received
            .price(rules, state, orig, self.terms.route_bonus);
        Some(Offer {
            forecast: forecast.hundredths(),
            forecast_q8: forecast,
            dispatched: sent.hundredths(),
            dispatched_q8: sent,
            dispatched_gold_q8: sent.gold,
            received: received.hundredths(),
            received_q8: received,
            connected_by_road,
        })
    }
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
pub fn quote(search: &mut Search<'_>, origin: CityId, destination: CityId) -> Option<Offer> {
    if origin == destination {
        return None;
    }
    let (rules, state) = (search.rules(), search.state());
    let orig = state.cities().get(origin)?;
    let dest = state.cities().get(destination)?;
    let international = orig.owner != dest.owner;
    let market = ForeignMarket {
        origin,
        destination,
        plot: dest.plot,
        actor: orig.owner,
        survey: None,
        terms: income::potential(rules, state, orig, dest),
        received: income::Receipt::observe(rules, state, orig, dest, false),
    };
    market.price(search, international)
}
