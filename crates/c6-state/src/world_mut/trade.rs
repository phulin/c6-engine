use super::*;
use crate::StandingOrder;
use c6_core::MovementPoints;

impl GameState {
    /// Authoritative trade graph. The reverse direction has independent
    /// eligibility, and can retain a different path between the same cities.
    pub fn trade_itinerary(&self, origin: CityId, destination: CityId) -> Option<&[PlotId]> {
        self.trade_routes
            .iter()
            .find(|(_, r)| r.origin == origin && r.destination == destination)
            .map(|(_, r)| r.path.as_slice())
            .or_else(|| {
                self.inactive_itineraries
                    .iter()
                    .find(|i| i.origin == origin && i.destination == destination)
                    .map(|i| i.path.as_slice())
            })
            .filter(|path| path.len() >= 2)
    }
}

impl WorldMut<'_> {
    /// A transfer destroys the old trade component. Retire reports only
    /// when the observer actually sees or surveys the site again.
    pub fn reconcile_post_reports(&mut self, actor: PlayerId, surveyed_world: bool) {
        let Some(p) = self.state.players.get_mut(actor) else {
            return;
        };
        let old = p.trading_post_reports.len();
        p.trading_post_reports.retain(|&(id, plot)| {
            (!surveyed_world && !p.visible.contains(plot.index()))
                || self.state.cities.get(id).is_some_and(|city| {
                    city.plot == plot && city.trading_posts.contains(actor.index())
                })
        });
        if old != p.trading_post_reports.len() {
            self.deltas.push(Delta::PlayerChanged { player: actor });
        }
    }

    pub(super) fn forget_city_itineraries(&mut self, city: CityId) {
        let entries = &mut self.state.inactive_itineraries;
        let old = entries.len();
        entries.retain(|i| i.origin != city && i.destination != city);
        if old != entries.len() {
            self.deltas.push(Delta::TradeRoutesChanged);
        }
    }

    /// XP2 keeps each edge's most recent successful itinerary. Losing a
    /// tunnel, crossing or refuelling post can prevent finding a new one
    /// without invalidating the old one. No empty or active paths live here.
    pub fn remember_itinerary(&mut self, origin: CityId, destination: CityId, path: Vec<PlotId>) {
        let s = &mut self.state;
        if origin == destination
            || path.len() < 2
            || s.cities.get(origin).map(|c| c.plot) != path.first().copied()
            || s.cities.get(destination).map(|c| c.plot) != path.last().copied()
            || s.trade_routes
                .iter()
                .any(|(_, r)| r.origin == origin && r.destination == destination)
        {
            return;
        }
        let entries = &mut s.inactive_itineraries;
        if let Some(existing) = entries
            .iter_mut()
            .find(|i| i.origin == origin && i.destination == destination)
        {
            if existing.path == path {
                return;
            }
            existing.path = path;
        } else {
            entries.push(crate::entities::Itinerary {
                origin,
                destination,
                path,
            });
        }
        self.deltas.push(Delta::TradeRoutesChanged);
    }

    /// Registration and cleanup both visit the cities that exist *now*.
    /// Intervening transfers can reset the counter before a route ends.
    fn update_trade_traffic(&mut self, owner: PlayerId, path: &[PlotId], adding: bool) {
        for &plot in path {
            if plot.index() >= self.state.board.plot_count() {
                continue;
            }
            if let Some((id, city)) = self.state.city_at_plot(plot)
                && city.owner != owner
            {
                self.edit_city(id, |c| {
                    let count = &mut c.foreign_routes_passing_through;
                    *count = if adding {
                        *count + 1
                    } else {
                        count.saturating_sub(1)
                    };
                });
            }
        }
    }

    pub fn add_trade_route(&mut self, route: TradeRoute) -> TradeRouteId {
        self.state
            .inactive_itineraries
            .retain(|i| i.origin != route.origin || i.destination != route.destination);
        self.update_trade_traffic(route.owner, &route.path, true);
        self.deltas.push(Delta::TradeRoutesChanged);
        self.state.trade_routes.insert(route)
    }

    pub fn remove_trade_route(&mut self, id: TradeRouteId) -> Option<TradeRoute> {
        let removed = self.state.trade_routes.remove(id)?;
        self.update_trade_traffic(removed.owner, &removed.path, false);
        self.remember_itinerary(removed.origin, removed.destination, removed.path.clone());
        self.deltas.push(Delta::TradeRoutesChanged);
        Some(removed)
    }

    pub fn edit_trade_route(&mut self, id: TradeRouteId, edit: impl FnOnce(&mut TradeRoute)) {
        if let Some(route) = self.state.trade_routes.get_mut(id) {
            let old = (route.owner, route.path.clone());
            edit(route);
            if route.owner != old.0 || route.path != old.1 {
                let new = (route.owner, route.path.clone());
                self.update_trade_traffic(old.0, &old.1, false);
                self.update_trade_traffic(new.0, &new.1, true);
            }
            self.deltas.push(Delta::TradeRoutesChanged);
        }
    }

    /// Ordinary progress does not re-register cities along the path.
    pub fn set_trade_route_remaining(&mut self, id: TradeRouteId, turns: u16) {
        if let Some(route) = self.state.trade_routes.get_mut(id) {
            route.turns_remaining = turns;
            self.deltas.push(Delta::TradeRoutesChanged);
        }
    }

    /// Cancellation returns a surviving Trader to its origin, falling back to
    /// its nearest remaining city if the origin was lost.
    pub fn cancel_trade_route(&mut self, id: TradeRouteId) {
        let Some(r) = self.remove_trade_route(id) else {
            return;
        };
        let Some(unit) = self.state.units.get(r.trader_unit) else {
            return;
        };
        let Some(owner) = self.state.players.get(r.owner) else {
            return;
        };
        let from = unit.plot;
        let to = owner
            .cities
            .iter()
            .filter_map(|&id| {
                let c = self.state.cities.get(id)?;
                Some((
                    id != r.origin || from == c.plot,
                    self.state.board.geometry().distance(from, c.plot),
                    c.plot,
                ))
            })
            .min_by_key(|&(fallback, distance, _)| (fallback, distance));
        if let Some((_, _, to)) = to
            && to != from
        {
            self.move_unit(r.trader_unit, to);
            self.edit_unit(r.trader_unit, |u| {
                u.movement = MovementPoints::ZERO;
                u.exit_cost = MovementPoints::ZERO;
                u.embarked = false;
                u.standing_order = StandingOrder::None;
                u.acted_this_turn = true;
            });
        }
    }
}
