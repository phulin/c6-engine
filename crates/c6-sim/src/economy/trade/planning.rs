//! Offers use an observer's last survey. The physical graph may have
//! found a different path through unseen terrain and stays private.
use super::*;

/// Only reuse a physical edge when the observer can inspect every tile.
/// In fog even the choice of corridor may reveal unseen improvements.
fn visible_path<'a>(
    state: &'a GameState,
    player: &c6_state::Player,
    from: CityId,
    to: CityId,
) -> Option<&'a [PlotId]> {
    state
        .trade_itinerary(from, to)
        .filter(|path| path.iter().all(|p| player.visible.contains(p.index())))
}

/// Validate a remembered connection through the same range and refueling
/// rules as actual dispatch, using only observed terrain and infrastructure.
pub fn observed_path(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
    posts: &[PlotId],
) -> bool {
    let (Some(orig), Some(dest)) = (state.cities().get(origin), state.cities().get(destination))
    else {
        return false;
    };
    let Some(player) = state.players().get(orig.owner) else {
        return false;
    };
    origin != destination
        && path::endpoints_revealed(player, orig.plot, dest.plot)
        && (visible_path(state, player, origin, destination).is_some()
            || path::Search::new(rules, state, orig.owner, origin)
                .observed(posts)
                .fresh(destination, orig.plot, dest.plot)
                .is_ok())
}

/// TradeKnowledge ignores path bonuses when valuing a future Trader.
/// Selecting a route for an existing Trader includes them.
pub struct Offer {
    pub corridor: Option<ObservedItinerary>,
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
    resources: Option<crate::modifiers::LocalResources>,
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
            let resources = crate::modifiers::LocalResources::count(rules, state, dest).foreign();
            Self {
                actor: orig.owner,
                resources: Some(resources),
                origin,
                destination,
                plot: dest.plot,
                terms: {
                    let mut terms = income::potential(rules, state, orig, dest);
                    terms.split_sender(rules, state, orig, dest.owner, resources);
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
        posts: &[PlotId],
    ) -> Option<Offer> {
        self.offer_with_history(rules, state, actor, posts, None)
    }

    pub fn offer_with_history(
        &self,
        rules: &CompiledRules,
        state: &GameState,
        actor: PlayerId,
        posts: &[PlotId],
        prior: Option<&ObservedItinerary>,
    ) -> Option<Offer> {
        let player = state.players().get(actor)?;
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
            return offer_with_history(rules, state, self.origin, self.destination, posts, prior);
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
            .reprice(rules, state, orig, self.received.owner, self.resources?);
        quote.price(rules, state, posts, prior, true)
    }

    fn price(
        &self,
        rules: &CompiledRules,
        state: &GameState,
        posts: &[PlotId],
        prior: Option<&ObservedItinerary>,
        international: bool,
    ) -> Option<Offer> {
        let orig = state.cities().get(self.origin)?;
        let player = state.players().get(orig.owner)?;
        // Even a cached quote must pass the same dispatch gate. A forecast
        // additionally requires a surveyed destination for non-majors.
        if !path::endpoints_revealed(player, orig.plot, self.plot)
            || !player.discovered.contains(self.plot.index())
        {
            return None;
        }
        let active = state
            .trade_routes()
            .iter()
            .any(|(_, r)| r.origin == self.origin && r.destination == self.destination);
        // Dispatch makes the last proposed itinerary a forward edge.
        // Before dispatch a proposal alone cannot bypass HasNewPath.
        let prior = prior.filter(|i| {
            (i.forward || active)
                && i.matches_market(state, orig.owner, self.origin, self.destination, self.plot)
        });
        let refresh = !active
            && player.units.iter().any(|&id| {
                state.units().get(id).is_some_and(|u| {
                    u.plot == orig.plot
                        && rules.unit(u.kind).flags.is_trader
                        && !is_active_trader(state, id)
                })
            });
        // The trade graph keeps a directed edge through dispatch and
        // expiry. New infrastructure alone cannot replace an active path.
        let forward = player
            .visible
            .contains(self.plot.index())
            .then(|| visible_path(state, player, self.origin, self.destination))
            .flatten();
        let (path, established) = if let Some(path) = forward {
            (path.to_vec(), true)
        } else if let Some(previous) = prior.filter(|_| !refresh) {
            (previous.plots.clone(), true)
        } else {
            let mut search =
                path::Search::new(rules, state, orig.owner, self.origin).observed(posts);
            // Idle graph updates use a fresh path, never a reverse edge.
            // A visible forward edge would already have won above. In fog
            // keep the observed refresh, including on a failed update.
            let result = if prior.is_some() || active {
                search.fresh(self.destination, orig.plot, self.plot)
            } else {
                search.new_route(self.destination, orig.plot, self.plot)
            };
            if result.is_ok() {
                let path = search.path();
                let surveyed = path.iter().all(|p| player.visible.contains(p.index()));
                (path, active || (refresh && !surveyed))
            } else {
                (prior?.plots.clone(), true)
            }
        };
        let connected_by_road = !international
            && established
            && path.iter().all(|&p| {
                if player.visible.contains(p.index()) {
                    state.board().route_tier(p) != c6_core::RouteTier::None
                } else {
                    player.remembered[p.index()].route_tier() != c6_core::RouteTier::None
                }
            });
        let sent = self
            .terms
            .origin(rules, state, orig, international, &path, Some(posts));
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
            corridor: (established || refresh).then_some(ObservedItinerary {
                forward: established,
                partner: self.received.owner,
                actor: orig.owner,
                origin: self.origin,
                destination: self.destination,
                plots: path,
            }),
        })
    }
}

/// A proposed corridor can be repriced after dispatch. Only a forward
/// edge survives a failed refresh or counts for road connectivity.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ObservedItinerary {
    forward: bool,
    partner: PlayerId,
    actor: PlayerId,
    origin: CityId,
    destination: CityId,
    plots: Vec<PlotId>,
}

impl ObservedItinerary {
    pub fn matches(
        &self,
        state: &GameState,
        actor: PlayerId,
        origin: CityId,
        destination: CityId,
        plot: PlotId,
    ) -> bool {
        self.forward && self.matches_market(state, actor, origin, destination, plot)
    }

    fn matches_market(
        &self,
        state: &GameState,
        actor: PlayerId,
        origin: CityId,
        destination: CityId,
        plot: PlotId,
    ) -> bool {
        actor == self.actor
            && origin == self.origin
            && self.destination == destination
            && self.plots.last() == Some(&plot)
            && state
                .cities()
                .get(origin)
                .is_some_and(|c| c.owner == actor && Some(&c.plot) == self.plots.first())
            && state.players().get(actor).is_some_and(|p| {
                self.plots.iter().all(|i| p.discovered.contains(i.index()))
                    && if p.visible.contains(plot.index()) || p.cities.contains(&destination) {
                        state
                            .cities()
                            .get(destination)
                            .is_some_and(|c| c.owner == self.partner && c.plot == plot)
                    } else {
                        let m = p.remembered[plot.index()];
                        m.district_city == Some(destination) && m.owner() == Some(self.partner)
                    }
            })
    }
}

pub fn offer(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
    posts: &[PlotId],
) -> Option<Offer> {
    offer_with_history(rules, state, origin, destination, posts, None)
}

pub fn offer_with_history(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
    posts: &[PlotId],
    prior: Option<&ObservedItinerary>,
) -> Option<Offer> {
    if origin == destination {
        return None;
    }
    let orig = state.cities().get(origin)?;
    let dest = state.cities().get(destination)?;
    let international = orig.owner != dest.owner;
    let market = ForeignMarket {
        origin,
        destination,
        plot: dest.plot,
        actor: orig.owner,
        resources: None,
        terms: income::potential(rules, state, orig, dest),
        received: income::Receipt::observe(rules, state, orig, dest, false),
    };
    market.price(rules, state, posts, prior, international)
}
