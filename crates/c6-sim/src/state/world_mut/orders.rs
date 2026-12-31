//! Preserve the issued route across checkpoints, including an unstarted
//! MoveVia leg. A continuing operation refreshes its path on activation.
use super::{UnitId, WorldMut};
use crate::state::game::QueuedOperation;
use crate::state::{UnitOrders, game::Waypoint};
use c6_core::PlotId;

impl WorldMut<'_> {
    /// Appending never runs the handler. The first request becomes the
    /// standing order and later requests keep their own flags and path.
    pub fn append_operation(
        &mut self,
        unit: UnitId,
        order: UnitOrders,
        avoid_capture: bool,
        steps: Vec<Waypoint>,
    ) {
        let Some(u) = self.state.units.get(unit) else {
            return;
        };
        if matches!(
            order,
            UnitOrders::IDLE
                | UnitOrders {
                    operation: Some(crate::state::Operation::Held(
                        crate::state::UnitOperation::Teleport
                    )),
                    ..
                }
                | UnitOrders {
                    operation: Some(crate::state::Operation::Active(
                        crate::state::UnitOperation::Teleport
                    )),
                    ..
                }
        ) {
            return;
        }
        if u.has_pending_operation() {
            self.state.operations.push((
                unit,
                QueuedOperation::Order {
                    order,
                    avoid_capture,
                    steps,
                },
            ));
        } else {
            self.change_order(unit, order, true);
            self.set_unit_avoid_capture(unit, avoid_capture);
            self.set_waypoints(unit, steps);
        }
    }

    pub fn append_teleport(&mut self, unit: UnitId, plot: PlotId) {
        let Some(u) = self.state.units.get(unit) else {
            return;
        };
        if !u.has_pending_operation() {
            self.change_order(
                unit,
                UnitOrders::active(crate::state::UnitOperation::Teleport),
                true,
            );
        }
        self.state.operations.push((
            unit,
            QueuedOperation::Teleport {
                plot,
                pushed: self.state.turn(),
            },
        ));
    }

    pub fn front_teleport(&self, unit: UnitId) -> Option<(PlotId, u32)> {
        let (_, QueuedOperation::Teleport { plot, pushed }) =
            self.state.operations.iter().find(|(id, _)| *id == unit)?
        else {
            return None;
        };
        Some((*plot, *pushed))
    }

    pub(super) fn discard_operations(&mut self, unit: UnitId) {
        self.state.operations.retain(|(id, _)| *id != unit);
    }

    pub fn complete_operation(&mut self, unit: UnitId) {
        let Some(u) = self.state.units.get(unit) else {
            return;
        };
        if matches!(
            u.orders,
            UnitOrders {
                operation: Some(crate::state::Operation::Active(
                    crate::state::UnitOperation::Teleport
                )),
                ..
            } | UnitOrders {
                operation: Some(crate::state::Operation::Held(
                    crate::state::UnitOperation::Teleport
                )),
                ..
            }
        ) && let Some(i) = self.state.operations.iter().position(|(id, _)| *id == unit)
        {
            self.state.operations.remove(i);
        }
        self.take_waypoints(unit);
        self.set_unit_avoid_capture(unit, false);
        let Some(i) = self.state.operations.iter().position(|(id, _)| *id == unit) else {
            self.change_order(unit, UnitOrders::IDLE, true);
            return;
        };
        if matches!(self.state.operations[i].1, QueuedOperation::Teleport { .. }) {
            self.change_order(
                unit,
                UnitOrders::active(crate::state::UnitOperation::Teleport),
                true,
            );
        } else if let (
            _,
            QueuedOperation::Order {
                order,
                avoid_capture,
                steps,
            },
        ) = self.state.operations.remove(i)
        {
            self.change_order(unit, order, true);
            self.set_unit_avoid_capture(unit, avoid_capture);
            self.set_waypoints(unit, steps);
        }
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
