//! Preserve the issued route across checkpoints, including an unstarted
//! MoveVia leg. A continuing operation refreshes its path on activation.
use super::{Delta, UnitId, WorldMut};
use crate::{StandingOrder, game::Waypoint};
use c6_core::PlotId;

impl WorldMut<'_> {
    /// An append never activates an idle unit. The next automation pass
    /// or completion of the current operation will start the queued work.
    pub fn append_teleport(&mut self, unit: UnitId, plot: PlotId) {
        let Some(u) = self.state.units.get(unit) else {
            return;
        };
        if !u.has_pending_operation() {
            self.edit_unit(unit, |u| u.standing_order = StandingOrder::Teleport);
        }
        self.state.teleports.push((unit, plot, self.state.turn()));
        self.deltas.push(Delta::OrderChanged { unit });
    }

    pub fn front_teleport(&self, unit: UnitId) -> Option<(PlotId, u32)> {
        self.state
            .teleports
            .iter()
            .find(|(id, _, _)| *id == unit)
            .map(|&(_, p, t)| (p, t))
    }

    pub(super) fn discard_teleports(&mut self, unit: UnitId) {
        let len = self.state.teleports.len();
        self.state.teleports.retain(|&(id, _, _)| id != unit);
        if self.state.teleports.len() != len {
            self.deltas.push(Delta::OrderChanged { unit });
        }
    }

    /// Completion consumes just the head. Cancellation and replacement
    /// instead remove every operation, even unstarted ones.
    pub fn complete_operation(&mut self, unit: UnitId) {
        let Some(u) = self.state.units.get(unit) else {
            return;
        };
        if matches!(
            u.standing_order,
            StandingOrder::Teleport | StandingOrder::HeldTeleport
        ) && let Some(i) = self
            .state
            .teleports
            .iter()
            .position(|&(id, _, _)| id == unit)
        {
            self.state.teleports.remove(i);
            self.deltas.push(Delta::OrderChanged { unit });
        }
        let queued = self.front_teleport(unit).is_some();
        self.edit_unit(unit, |u| {
            u.standing_order = if queued {
                StandingOrder::Teleport
            } else {
                StandingOrder::None
            }
        });
    }

    pub fn take_waypoints(&mut self, unit: UnitId) -> Vec<Waypoint> {
        let Some(i) = self.state.waypoints.iter().position(|(id, _)| *id == unit) else {
            return Vec::new();
        };
        let (_, steps) = self.state.waypoints.swap_remove(i);
        self.deltas.push(Delta::OrderChanged { unit });
        steps
    }

    pub fn set_waypoints(&mut self, unit: UnitId, steps: Vec<Waypoint>) {
        self.take_waypoints(unit);
        if !steps.is_empty() {
            self.state.waypoints.push((unit, steps));
            self.deltas.push(Delta::OrderChanged { unit });
        }
    }

    /// Changes to the map or access rights may open a better route as well
    /// as close the old one. Keep the destination and replan on activation.
    pub fn invalidate_waypoints(&mut self) {
        if self.state.waypoints.is_empty() {
            return;
        }
        if self.deltas.entries().iter().any(|d| {
            matches!(
                d,
                Delta::PlotChanged { .. }
                    | Delta::DistrictChanged { .. }
                    | Delta::CityFounded { .. }
                    | Delta::CityOwnerChanged { .. }
                    | Delta::CityRemoved { .. }
                    | Delta::DiplomacyChanged { .. }
                    | Delta::FullRebuild
            )
        }) {
            for (unit, _) in self.state.waypoints.drain(..) {
                self.deltas.push(Delta::OrderChanged { unit });
            }
        }
    }
}
