use super::*;
use crate::movement::{exploration, profile::Member};

impl SpatialQueries<'_> {
    /// Fixed regional search for a barbarian scout's first exploration pass.
    /// Only publish a discovered stop along the route. The goal and
    /// placement checks on unrevealed land remain private.
    pub fn barbarian_scout_regional_stop(&mut self, unit: UnitId) -> Option<PlotId> {
        let u = self.own(unit)?;
        let player = self.state.players().get(self.actor)?;
        if player.kind != c6_state::PlayerKind::Barbarian
            || self.actor != self.state.active_player()
            || self.next_activation
            || u.movement.is_zero()
            || u.hp < Unit::MAX_HP / 2
            || !u
                .tribe
                .and_then(|id| self.state.tribes().get(id.index()))
                .is_some_and(|t| t.scout == unit && t.report.is_none())
        {
            return None;
        }
        let member = Member::resolve(self.rules, self.state, u).ok()?;
        let goal = exploration::regional_goal(
            self,
            self.rules,
            self.state,
            self.runtime,
            u,
            &member,
            None,
        )?;
        let path = self.exploration_route(unit, goal, false, false)?;
        // take_path_to can extract any cached stop by ID. Drop the
        // private portion of the route even if no stop qualifies.
        let visible_len = path
            .iter()
            .take_while(|a| a.turn == 0 && player.discovered.contains(a.plot.index()))
            .count();
        let route = &mut self.scratch.paths.results;
        route.truncate(visible_len);
        route.iter().rev().find(|a| a.can_stop).map(|a| a.plot)
    }
}
