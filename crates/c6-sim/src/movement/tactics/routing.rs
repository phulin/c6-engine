use super::super::profile::UnitMoveProfile;
use super::*;
use crate::movement::search::MovementPolicy;

/// A legal station on the observed board, bound to the query's snapshot
/// and actor. Consumers can validate it without exposing the backing state.
pub struct ObservedStop<'a> {
    state: &'a GameState,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
}

impl ObservedStop<'_> {
    pub fn validated(&self, state: &GameState, actor: PlayerId) -> Option<(UnitId, PlotId)> {
        (self.actor == actor && std::ptr::eq(state, self.state)).then_some((self.unit, self.plot))
    }
}

impl<'a> SpatialQueries<'a> {
    /// Direct portal crossing between explored exits, given the detected
    /// occupants. Execution still validates the actual exit.
    pub fn can_cross_tunnel(&mut self, id: UnitId, to: PlotId) -> bool {
        let Some(u) = self.own(id) else {
            return false;
        };
        if !super::super::orders::accepts_move_to(self.state.rules(), u) {
            return false;
        }
        let Ok(cursor) = super::super::formation_cursor(self.state, *u) else {
            return false;
        };
        let Some(profile) = UnitMoveProfile::new(self.state, u) else {
            return false;
        };
        let Some(nav) = self
            .nav()
            .filter(|nav| nav.portals(cursor.plot).any(|p| p == to))
        else {
            return false;
        };
        if nav.conflict(&profile, to) {
            return false;
        }
        let Some(step) = profile.step(nav.edge(cursor.plot, to, 6), cursor.embarked) else {
            return false;
        };
        cursor.movement.can_enter(
            step.cost,
            if cursor.has_moved {
                MovementPoints::MAX
            } else {
                cursor.movement_start
            },
        )
    }

    /// Placement only. A station can be legal beyond the two-turn horizon.
    pub fn observed_stop(&mut self, unit: UnitId, plot: PlotId) -> Option<ObservedStop<'a>> {
        let u = self.own(unit)?;
        if plot.index() >= self.state.board().plot_count()
            || !self
                .state
                .players()
                .get(self.actor)?
                .discovered
                .contains(plot.index())
        {
            return None;
        }
        if u.plot != plot {
            let profile = UnitMoveProfile::new(self.state, u)?;
            let nav = self.nav()?;
            if !nav.passable(&profile, plot) || nav.conflict(&profile, plot) {
                return None;
            }
        }
        Some(ObservedStop {
            state: self.state,
            actor: self.actor,
            unit,
            plot,
        })
    }

    /// Search known terrain, rejecting nonzero exposure while leaving
    /// turn-one positions. The restriction can apply solely to water edges.
    pub fn route_avoiding(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        exposure: &[u16],
        water_only: bool,
    ) -> Option<&[Arrival]> {
        self.route_with_policy(
            unit,
            Target::Restricted(
                goal,
                search::Exposure {
                    levels: exposure,
                    water_only,
                },
            ),
        )
    }

    /// Only an active barbarian scout receives Homeland's expected new
    /// and unseen counts and known-road flag for its reachable stops.
    /// Equal scores are resolved in exploration path-cost order.
    pub fn barbarian_scout_outlooks(
        &mut self,
        unit: UnitId,
        mut visit: impl FnMut(PlotId, u32, u32, bool),
    ) {
        let Some(u) = self.own(unit) else { return };
        let Some(player) = self.state.players().get(self.actor) else {
            return;
        };
        if !self.can_explore_with_scout(unit) && !self.can_patrol(unit) {
            return;
        }
        if !self.run::<true>(
            u,
            Target::Order {
                goal: None,
                policy: search::RoutePolicy::SCOUT,
                avoid: None,
            },
            None,
        ) {
            return;
        }
        let range = crate::visibility::sight_range(self.state, u);
        for a in &self.scratch.paths.results {
            let p = a.plot;
            if !a.can_stop
                || p == u.plot
                || !player.discovered.contains(p.index())
                || self.state.units_at(p).any(|id| {
                    self.state.units().get(id).is_some_and(|other| {
                        self.state.rules().unit(other.kind).on_primary_layer()
                            && crate::visibility::sees_unit(self.state, player, other)
                    })
                })
            {
                continue;
            }
            let (fresh, unseen, road) =
                crate::visibility::scout_counts(self.state, player, p, range);
            visit(p, fresh, unseen, road);
        }
    }

    pub(in crate::movement) fn exploration_reach(
        &mut self,
        unit: UnitId,
        danger: &[u16],
    ) -> &[Arrival] {
        let Some(u) = self.own(unit) else { return &[] };
        if !self.run::<true>(u, Target::ExplorationReach(danger), None) {
            return &[];
        }
        &self.scratch.paths.results
    }

    /// TestMoveTo(0) checks access with ordinary weights and permissions.
    pub(in crate::movement) fn test_goal(&mut self, unit: UnitId, goal: PlotId) -> bool {
        self.own(unit)
            .is_some_and(|u| self.run::<false>(u, Target::Test(goal), None))
    }

    /// Planning::CanReach includes visible occupied targets under
    /// ALLOW_ATTACK placement, before deciding which weapon to use.
    pub fn can_reach_defender(&mut self, unit: UnitId, goal: PlotId, turns: u32) -> bool {
        if goal.index() >= self.state.board().plot_count()
            || !self
                .state
                .players()
                .get(self.actor)
                .is_some_and(|p| p.visible.contains(goal.index()))
        {
            return false;
        }
        self.planner_can_reach(unit, goal, turns, 0, false)
    }

    /// Approach the first legal, discovered firing position in path-cost order.
    pub fn route_to_ring(
        &mut self,
        unit: UnitId,
        center: PlotId,
        range: u32,
    ) -> Option<&[Arrival]> {
        if center.index() >= self.state.board().plot_count() {
            return None;
        }
        self.route_with_policy(unit, Target::Ring(center, range))
    }

    /// Regenerate a flagged leg before falling back to the requested goal.
    pub fn operation_path(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        retry: Option<PlotId>,
        policy: Option<MovementPolicy<'_>>,
        hint: &[PlotId],
    ) -> Option<&[Arrival]> {
        // UpdatePathCache keeps the old leg across changes of orders.
        // Keep the requested destination available if that leg fails.
        let cached = hint.last().copied();
        if let Some(end) = cached
            && self.valid_suffix(self.own(unit)?, Some(end), end, hint)
        {
            self.cached = CachedSearch::Path(unit);
            return Some(&self.scratch.paths.results);
        }
        if let Some(end) = retry.or(cached).filter(|&end| end != goal) {
            let found = match policy {
                Some(p) => self.ordered(unit, end, p),
                None => self.route(unit, end),
            }
            .is_some();
            if found {
                return Some(&self.scratch.paths.results);
            }
        }
        match policy {
            None => self.route(unit, goal),
            Some(p) => self.ordered(unit, goal, p),
        }
    }

    /// Resolve live risk once, before entering the weighted formation search.
    pub fn ordered(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        policy: MovementPolicy<'_>,
    ) -> Option<&[Arrival]> {
        use search::{Danger, Exposure};
        let risk;
        let exposure;
        let influence;
        let avoid = match policy.danger {
            Danger::Avoid(exposure) => Some(exposure),
            Danger::Capture => {
                risk = self.civilian_danger();
                exposure = risk.for_goal(goal);
                Some(Exposure {
                    levels: &exposure,
                    water_only: false,
                })
            }
            // Standard 46, 248375. A galley may enter threatened coastal water.
            Danger::Embarked
                if self.state.rules().unit(self.own(unit)?.kind).domain
                    == c6_rules::Domain::Land =>
            {
                influence = self.take_observed_influence();
                Some(Exposure {
                    levels: &influence,
                    water_only: true,
                })
            }
            Danger::Influence
                if self
                    .state
                    .players()
                    .get(self.actor)?
                    .human_difficulty
                    .is_some() =>
            {
                influence = self.observed_influence();
                Some(Exposure {
                    levels: &influence,
                    water_only: false,
                })
            }
            Danger::Ignore | Danger::Embarked | Danger::Influence => None,
        };
        self.route_with_policy(
            unit,
            Target::Order {
                goal: Some(goal),
                policy: policy.route,
                avoid,
            },
        )
    }

    pub(super) fn route_with_policy(
        &mut self,
        unit: UnitId,
        target: Target<'_>,
    ) -> Option<&[Arrival]> {
        let Some(u) = self.own(unit) else {
            self.invalidate_paths();
            return None;
        };
        if !self.run::<false>(u, target, None) {
            return None;
        }
        self.cached = CachedSearch::Path(unit);
        Some(&self.scratch.paths.results)
    }
}
