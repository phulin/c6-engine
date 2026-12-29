use super::*;
use crate::{StandingOrder, entities::TradeHistory};
use c6_core::MovementPoints;

impl GameState {
    /// Includes former city components even when their CityId now
    /// identifies a replacement. Only the latest path survives a refresh.
    pub fn trade_history(&self) -> impl Iterator<Item = (TradeHistory, &[PlotId])> {
        self.trade_edges.iter().filter_map(|edge| {
            let mut record = *edge.history.as_deref()?;
            if let Some(route) = self.trade_routes.get(record.last_route) {
                (record.index, record.outward) = route.cursor();
                record.trader = route.trader_unit;
                record.started_turn = route.started_turn;
                Some((record, route.path.as_slice()))
            } else {
                Some((record, edge.path.as_slice()))
            }
        })
    }

    /// Authoritative trade graph. The reverse direction has independent
    /// eligibility, and can retain a different path between the same cities.
    pub fn trade_itinerary(&self, origin: CityId, destination: CityId) -> Option<&[PlotId]> {
        self.trade_routes
            .iter()
            .find(|(_, r)| r.origin == origin && r.destination == destination)
            .map(|(_, r)| r.path.as_slice())
            .or_else(|| {
                self.trade_edges
                    .iter()
                    .find(|i| i.current(origin, destination))
                    .map(|i| i.path.as_slice())
            })
            .filter(|path| path.len() >= 2)
    }
}

impl WorldMut<'_> {
    /// The moment key publishes the AgeChanged delta for both the
    /// award and its immutable route details.
    pub fn remember_railroad(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        cities: [CityId; 2],
    ) -> Option<bool> {
        let [first, second] = cities;
        let a = self.state.cities.get(first)?;
        let b = self.state.cities.get(second)?;
        if first == second || a.owner != player || b.owner != player {
            return None;
        }
        let names = [a.name.clone(), b.name.clone()];
        let key = crate::MomentKey::RailroadConnection;
        let world_first = !self.state.history.iter().any(|&(_, k)| k == key);
        if !self.remember_moment(player, key) {
            return None;
        }
        let record = crate::game::RailroadConnection {
            turn: self.state.turn(),
            plot,
            cities: names,
            world_first,
        };
        self.state.railroads.push((player, record));
        Some(world_first)
    }

    pub fn report_trading_post(&mut self, report: crate::delta::TradingPostReport) {
        self.deltas.push(Delta::TradingPostCreated(report));
    }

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

    fn retire_city_itineraries(&mut self, city: CityId) {
        let entries = &mut self.state.trade_edges;
        let mut changed = false;
        entries.retain_mut(|edge| {
            if edge.origin != city && edge.destination != city {
                return true;
            }
            let Some(history) = &mut edge.history else {
                changed = true;
                return false;
            };
            changed |= !history.retired;
            history.retired = true;
            true
        });
        if changed {
            self.deltas.push(Delta::TradeRoutesChanged);
        }
    }

    fn trade_edge(
        &mut self,
        origin: CityId,
        destination: CityId,
    ) -> &mut crate::entities::Itinerary {
        let edges = &mut self.state.trade_edges;
        let index = edges
            .iter()
            .position(|e| e.current(origin, destination))
            .unwrap_or_else(|| {
                edges.push(crate::entities::Itinerary {
                    origin,
                    destination,
                    path: Vec::new(),
                    history: None,
                });
                self.deltas.push(Delta::TradeRoutesChanged);
                edges.len() - 1
            });
        &mut edges[index]
    }

    /// UpdatePaths creates the directed edge before attempting a search.
    /// Failure still fixes its removal order, but leaves any old path intact.
    pub fn refresh_trade_edge(
        &mut self,
        origin: CityId,
        destination: CityId,
        path: Option<Vec<PlotId>>,
    ) {
        if origin == destination
            || self.state.cities.get(origin).is_none()
            || self.state.cities.get(destination).is_none()
        {
            return;
        }
        if let Some(path) = path {
            self.remember_itinerary(origin, destination, path);
        } else {
            self.trade_edge(origin, destination);
        }
    }

    /// Losing a tunnel, crossing or refuelling post can prevent finding a
    /// new itinerary without invalidating an existing path.
    pub fn remember_itinerary(&mut self, origin: CityId, destination: CityId, path: Vec<PlotId>) {
        let s = &self.state;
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
        let edge = self.trade_edge(origin, destination);
        if edge.path != path {
            edge.path = path;
            self.deltas.push(Delta::TradeRoutesChanged);
        }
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
        self.update_trade_traffic(route.owner, &route.path, true);
        let (origin, destination) = (route.origin, route.destination);
        let recipient = self
            .state
            .cities
            .get(destination)
            .map_or(PlayerId::NONE, |c| c.owner);
        let sender = route.owner;
        let trader = route.trader_unit;
        let started_turn = route.started_turn;
        let id = self.state.trade_routes.insert(route);
        let edge = self.trade_edge(origin, destination);
        edge.path = Vec::new();
        let starts = edge.history.as_ref().map_or(1, |h| h.starts + 1);
        edge.history = Some(Box::new(TradeHistory {
            origin,
            destination,
            sender,
            recipient,
            starts,
            removals: starts - 1,
            last_route: id,
            trader,
            started_turn,
            index: 0,
            outward: true,
            retired: false,
        }));
        self.deltas.push(Delta::TradeRoutesChanged);
        id
    }

    pub fn remove_trade_route(&mut self, id: TradeRouteId) -> Option<TradeRoute> {
        let removed = self.state.trade_routes.remove(id)?;
        self.update_trade_traffic(removed.owner, &removed.path, false);
        let edge = self.trade_edge(removed.origin, removed.destination);
        edge.path.clone_from(&removed.path);
        if let Some(h) = &mut edge.history {
            h.removals += 1;
            h.started_turn = removed.started_turn;
            h.trader = removed.trader_unit;
            (h.index, h.outward) = removed.cursor();
        }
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

    pub fn cancel_trade_route(&mut self, id: TradeRouteId) {
        if let Some(route) = self.remove_trade_route(id) {
            self.relocate_trader(route.trader_unit, Some(route.origin));
        }
    }

    /// Remove the entire set before processing relocation. War and sanctions
    /// collect outgoing edges first, then incoming edges per opponent.
    pub fn cancel_trade_pairs(&mut self, actor: PlayerId, opponents: &[PlayerId]) {
        let mut routes = Vec::new();
        for &other in opponents {
            for (from, to) in [(actor, other), (other, actor)] {
                self.collect_trade_edges(&mut routes, |r| {
                    r.owner == from
                        && self
                            .state
                            .cities
                            .get(r.destination)
                            .is_some_and(|c| c.owner == to)
                });
            }
        }
        self.recall_traders(routes);
    }

    pub(super) fn cancel_city_trade(&mut self, city: CityId) {
        let mut routes = Vec::new();
        self.collect_trade_edges(&mut routes, |r| r.origin == city || r.destination == city);
        self.recall_traders(routes);
        self.retire_city_itineraries(city);
    }

    fn collect_trade_edges(
        &self,
        routes: &mut Vec<TradeRouteId>,
        matches: impl Fn(&TradeRoute) -> bool,
    ) {
        let start = routes.len();
        routes.extend(
            self.state
                .trade_routes
                .iter()
                .filter_map(|(id, route)| matches(route).then_some(id)),
        );
        routes[start..].sort_by_cached_key(|&id| {
            let route = self.state.trade_routes.get(id).unwrap();
            self.state
                .trade_edges
                .iter()
                .position(|e| e.current(route.origin, route.destination))
        });
    }

    fn recall_traders(&mut self, routes: Vec<TradeRouteId>) {
        let removed: Vec<_> = routes
            .into_iter()
            .filter_map(|id| self.remove_trade_route(id))
            .collect();
        for route in removed {
            self.relocate_trader(route.trader_unit, Some(route.origin));
        }
    }

    /// The preferred home wins if it survives. A lost home and idle
    /// displacement both use nearest distance, keeping the first local slot.
    pub fn relocate_trader(&mut self, trader: UnitId, preferred: Option<CityId>) {
        let Some(unit) = self.state.units.get(trader) else {
            return;
        };
        if unit.hp <= 0
            || self
                .state
                .trade_routes
                .iter()
                .any(|(_, r)| r.trader_unit == trader)
        {
            return;
        }
        let Some(owner) = self.state.players.get(unit.owner) else {
            return;
        };
        let from = unit.plot;
        let nearest = owner
            .cities_in_slot_order()
            .filter_map(|id| Some((id, self.state.cities.get(id)?.plot)))
            .min_by_key(|&(id, plot)| {
                (
                    Some(id) != preferred || plot == from,
                    self.state.board.geometry().distance(from, plot),
                )
            });
        if let Some((_, to)) = nearest
            && to != from
        {
            self.move_unit(trader, to);
            self.edit_unit(trader, |u| {
                u.movement = MovementPoints::ZERO;
                u.embarked = false;
                u.fortified_turns = 0;
                u.standing_order = StandingOrder::None;
                u.acted_this_turn = true;
            });
        }
    }
}
