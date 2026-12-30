//! Preserve the issued route across checkpoints, including an unstarted
//! MoveVia leg. A continuing operation refreshes its path on activation.
use super::{UnitId, WorldMut};
use crate::state::{StandingOrder, game::Waypoint};
use c6_core::PlotId;

impl WorldMut<'_> {
    /// An append never activates an idle unit. The next automation pass
    /// or completion of the current operation will start the queued work.
    pub fn append_teleport(&mut self, unit: UnitId, plot: PlotId) {
        self.operation(|this| {
            let Some(u) = this.state.units.get(unit) else {
                return;
            };
            if !u.has_pending_operation() {
                this.edit_unit(unit, |u| u.standing_order = StandingOrder::Teleport);
            }
            this.state.teleports.push((unit, plot, this.state.turn()));
        })
    }

    pub fn front_teleport(&self, unit: UnitId) -> Option<(PlotId, u32)> {
        self.state
            .teleports
            .iter()
            .find(|(id, _, _)| *id == unit)
            .map(|&(_, p, t)| (p, t))
    }

    pub(super) fn discard_teleports(&mut self, unit: UnitId) {
        self.state.teleports.retain(|&(id, _, _)| id != unit);
    }

    /// Completion consumes just the head. Cancellation and replacement
    /// instead remove every operation, even unstarted ones.
    pub fn complete_operation(&mut self, unit: UnitId) {
        self.operation(|this| {
            let Some(u) = this.state.units.get(unit) else {
                return;
            };
            if matches!(
                u.standing_order,
                StandingOrder::Teleport | StandingOrder::HeldTeleport
            ) && let Some(i) = this
                .state
                .teleports
                .iter()
                .position(|&(id, _, _)| id == unit)
            {
                this.state.teleports.remove(i);
            }
            let queued = this.front_teleport(unit).is_some();
            this.edit_unit(unit, |u| {
                u.standing_order = if queued {
                    StandingOrder::Teleport
                } else {
                    StandingOrder::None
                }
            });
        })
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
        let rules = self.rules;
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
