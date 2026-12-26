use super::*;
use crate::StandingOrder;
use c6_core::MovementPoints;

impl WorldMut<'_> {
    pub fn add_trade_route(&mut self, route: TradeRoute) -> TradeRouteId {
        self.deltas.push(Delta::TradeRoutesChanged);
        self.state.trade_routes.insert(route)
    }

    pub fn remove_trade_route(&mut self, id: TradeRouteId) -> Option<TradeRoute> {
        let removed = self.state.trade_routes.remove(id)?;
        self.deltas.push(Delta::TradeRoutesChanged);
        Some(removed)
    }

    pub fn edit_trade_route(&mut self, id: TradeRouteId, edit: impl FnOnce(&mut TradeRoute)) {
        if let Some(route) = self.state.trade_routes.get_mut(id) {
            edit(route);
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
