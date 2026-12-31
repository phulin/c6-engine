use super::*;
use crate::movement::search::MovementPolicy;
use crate::movement::{exploration, profile::Member};

impl<'a> SpatialQueries<'a> {
    /// Move Unit first checks a one-turn arrival on the camp itself.
    /// If that fails it tries TestMoveTo with future blockers ignored.
    pub fn blocked_scout_report(&mut self, scout: UnitId) -> Option<c6_core::TribeId> {
        let unit = self.own(scout)?;
        let id = unit.tribe?;
        let tribe = self.state.tribes().get(id.index())?;
        let player = self.state.players().get(self.actor)?;
        if player.kind != crate::state::PlayerKind::Barbarian
            || !tribe.alive
            || tribe.scout != scout
            || tribe.report.is_none()
            || self.planner_can_reach(scout, tribe.camp, 1, 0, false)
        {
            return None;
        }
        let camp = tribe.camp;
        let invalid = player.visible.contains(camp.index())
            && self.state.rules().unit(unit.kind).domain == Domain::Sea
            && !self.observed_naval_terrain(camp);
        (invalid
            || self
                .ordered(scout, camp, MovementPolicy::PROJECTED)
                .is_none())
        .then_some(id)
    }

    /// A sighting does not interrupt Homeland's remaining passes when
    /// the scout cannot accept the return assignment.
    pub fn can_explore_with_scout(&mut self, unit: UnitId) -> bool {
        self.actor == self.state.active_player()
            && !self.next_activation
            && self
                .state
                .players()
                .get(self.actor)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::Barbarian)
            && self.own(unit).is_some_and(|u| {
                !u.movement.is_zero()
                    && u.hp >= Unit::MAX_HP / 2
                    && u.tribe
                        .and_then(|id| self.state.tribes().get(id.index()))
                        .is_some_and(|t| {
                            t.scout == unit
                                && (t.report.is_none() || self.blocked_scout_report(unit).is_some())
                        })
            })
    }

    /// Reuse the scout's movement permissions and land area across local
    /// candidates and the final stops on ordered and regional paths.
    pub fn scout_stop_test(
        &mut self,
        unit: UnitId,
    ) -> Option<impl FnMut(PlotId) -> bool + use<'a>> {
        if !self.can_explore_with_scout(unit) {
            return None;
        }
        let s = self.state;
        let player = s.players().get(self.actor)?;
        let u = self.own(unit)?;
        let member = Member::resolve(s, u).ok()?;
        let mut area = None;
        Some(move |p| exploration::valid_stop(s, player, u, &member, &mut area, p))
    }

    /// Fixed regional search for a barbarian scout's first exploration pass.
    /// Only publish a discovered stop along the route. The goal and
    /// placement checks on unrevealed land remain private.
    pub fn barbarian_scout_regional_stop(&mut self, unit: UnitId) -> Option<PlotId> {
        let u = self.own(unit)?;
        let player = self.state.players().get(self.actor)?;
        if !self.can_explore_with_scout(unit) {
            return None;
        }
        let member = Member::resolve(self.state, u).ok()?;
        let goal = exploration::regional_goal(
            self,
            crate::World::from_parts(self.state, self.runtime),
            u,
            &member,
            None,
        )?;
        let path = self.ordered(unit, goal, MovementPolicy::explore(false, false))?;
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
