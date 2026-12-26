//! Remaining waypoints are part of an issued order. Keeping them across a
//! checkpoint preserves the chosen route when other units move out of its way.
use super::{Delta, UnitId, WorldMut};
use crate::game::Waypoint;

impl WorldMut<'_> {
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
