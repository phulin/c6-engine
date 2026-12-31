//! Preserve the issued route across checkpoints, including an unstarted
//! MoveVia leg. A continuing operation refreshes its path on activation.
use super::{UnitId, WorldMut};
use crate::state::{UnitOperation, UnitOrders, game::Waypoint};
use c6_core::PlotId;

impl WorldMut<'_> {
    // Bermuda may be crossed more than once on a route. Record the
    // exits in encounter order without exposing them to the controller.
    pub(crate) fn record_teleport_exit(&mut self, unit: UnitId, plot: PlotId) {
        if !self.unit(unit).has_pending_operation() {
            self.set_unit_orders(unit, UnitOrders::active(UnitOperation::Teleport));
        }
        self.state
            .teleport_exits
            .push((unit, plot, self.state.turn()));
    }

    pub(crate) fn teleport_exit(&self, unit: UnitId) -> Option<(PlotId, u32)> {
        self.state
            .teleport_exits
            .iter()
            .find_map(|&(id, plot, turn)| (id == unit).then_some((plot, turn)))
    }

    pub(super) fn discard_teleports(&mut self, unit: UnitId) {
        self.state.teleport_exits.retain(|&(id, ..)| id != unit);
    }

    pub fn complete_operation(&mut self, unit: UnitId) {
        let Some(u) = self.state.units.get(unit) else {
            return;
        };
        if u.orders.kind() == Some(UnitOperation::Teleport)
            && let Some(i) = self
                .state
                .teleport_exits
                .iter()
                .position(|&(id, ..)| id == unit)
        {
            self.state.teleport_exits.remove(i);
        }
        self.take_waypoints(unit);
        self.set_unit_avoid_capture(unit, false);
        let next = if self.teleport_exit(unit).is_some() {
            UnitOrders::active(UnitOperation::Teleport)
        } else {
            UnitOrders::IDLE
        };
        self.set_unit_orders(unit, next);
    }

    pub fn take_waypoints(&mut self, unit: UnitId) -> Vec<Waypoint> {
        let Some(i) = self.state.waypoints.iter().position(|(id, _)| *id == unit) else {
            return Vec::new();
        };
        let (_, steps) = self.state.waypoints.swap_remove(i);

        steps
    }

    pub fn set_waypoints(&mut self, unit: UnitId, steps: Vec<Waypoint>) {
        self.take_waypoints(unit);
        if !steps.is_empty() {
            self.state.waypoints.push((unit, steps));
        }
    }

    /// A friendly unit taking the next stop after a civilian has planned
    /// its route forces a fresh search during closing automation. An
    /// existing stack was already considered in the original search.
    pub fn invalidate_blocked_waypoints(&mut self, arrival: UnitId) {
        let rules = self.state.rules();
        if self.state.waypoints.is_empty() {
            return;
        }
        let incoming = self.state.units.get(arrival).unwrap();
        self.state.waypoints.retain(|(unit, steps)| {
            if steps.last().is_some_and(|step| step.plot == incoming.plot)
                && let Some(u) = self.state.units.get(*unit)
                && u.owner == incoming.owner
                && u.avoid_capture
                && rules
                    .unit(u.kind)
                    .shares_stack_slot(rules.unit(incoming.kind))
            {
                return false;
            }
            true
        });
    }

    /// Changes to the map or access rights may open a better route as well
    /// as close the old one. Keep the destination and replan on activation.
    pub fn invalidate_waypoints(&mut self) {
        self.state.waypoints.clear();
    }
}
