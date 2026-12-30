use super::super::profile::UnitMoveProfile;
use super::*;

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
        if !super::super::orders::accepts_move_to(self.rules, u) {
            return false;
        }
        let Ok(cursor) = super::super::formation_cursor(self.rules, self.state, *u) else {
            return false;
        };
        let Some(profile) = UnitMoveProfile::new(self.rules, self.state, u) else {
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
        let Some(step) = nav.step::<false>(&profile, cursor.plot, to, 6, cursor.embarked) else {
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
            let profile = UnitMoveProfile::new(self.rules, self.state, u)?;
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
        self.route_with_policy(unit, Target::Restricted(goal, exposure, water_only))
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
        if !self.can_explore_with_scout(unit) {
            return;
        }
        self.indexed_reach = false;
        self.last_path = None;
        self.last_reach = None;
        if !search::run::<true>(
            self.rules,
            self.state,
            self.runtime,
            &mut self.scratch.nav,
            &mut self.scratch.paths,
            u,
            NavView::Observed(self.actor),
            Target::Scout,
            usize::MAX,
        ) {
            return;
        }
        let range = crate::visibility::sight_range(self.rules, self.state, u);
        for a in &self.scratch.paths.results {
            let p = a.plot;
            if !a.can_stop
                || p == u.plot
                || !player.discovered.contains(p.index())
                || self.runtime.units_at(p).any(|id| {
                    self.state.units().get(id).is_some_and(|other| {
                        crate::visibility::sees_unit(self.rules, self.state, player, other)
                    })
                })
            {
                continue;
            }
            let (fresh, unseen, road) =
                crate::visibility::scout_counts(self.rules, self.state, player, p, range);
            visit(p, fresh, unseen, road);
        }
    }

    pub(in crate::movement) fn exploration_reach(
        &mut self,
        unit: UnitId,
        danger: &[u16],
    ) -> &[Arrival] {
        self.indexed_reach = false;
        self.last_path = None;
        self.last_reach = None;
        let Some(u) = self.own(unit) else { return &[] };
        if !search::run::<true>(
            self.rules,
            self.state,
            self.runtime,
            &mut self.scratch.nav,
            &mut self.scratch.paths,
            u,
            NavView::Observed(self.actor),
            Target::ExplorationReach(danger),
            usize::MAX,
        ) {
            return &[];
        }
        &self.scratch.paths.results
    }

    // TestMoveTo(0) checks access without exploration weights or the
    // movement operation's combat restrictions.
    pub(in crate::movement) fn test_exploration_goal(
        &mut self,
        unit: UnitId,
        goal: PlotId,
    ) -> bool {
        self.indexed_reach = false;
        self.last_path = None;
        self.last_reach = None;
        let Some(u) = self.own(unit) else {
            return false;
        };
        search::run::<false>(
            self.rules,
            self.state,
            self.runtime,
            &mut self.scratch.nav,
            &mut self.scratch.paths,
            u,
            crate::movement::exploration_view(self.rules, self.state, u),
            Target::MoveTo(goal),
            usize::MAX,
        )
    }

    /// Formation MoveTo(0) uses the weighted queue with the live movement
    /// balance, without an attack or future-blocker exemption. Unknown
    /// plots use the same formation domain assumptions as the order.
    pub fn ordered_route(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.route_with_policy(unit, Target::MoveTo(goal))
    }

    /// Attack-enabled MoveTo. Only the visible destination can be entered
    /// through a hostile formation. The final edge still needs a live attack.
    pub fn attack_route(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        let player = self.state.players().get(self.actor)?;
        if goal.index() >= self.state.board().plot_count() || !player.visible.contains(goal.index())
        {
            return None;
        }
        self.route_with_policy(unit, Target::Attack(goal, false))
    }

    // The issued destination was visible. A refreshed first-turn stop
    // need not be visible and cannot grant sight of hidden occupants.
    pub(crate) fn attack_leg(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.route_with_policy(unit, Target::Attack(goal, true))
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

    /// Formation exploration (0x40).
    pub fn exploration_route(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        avoid_enemy_territory: bool,
        ignore_future_blockers: bool,
    ) -> Option<&[Arrival]> {
        let automated = self
            .state
            .players()
            .get(self.actor)?
            .human_difficulty
            .is_some();
        let danger = automated.then(|| self.observed_influence());
        self.route_with_policy(
            unit,
            Target::Explore {
                goal,
                avoid_territory: avoid_enemy_territory,
                ignore_future: ignore_future_blockers,
                exposure: danger.as_deref(),
            },
        )
    }

    /// MoveTo with 0x1000 can cross unexplored terrain and assume that an
    /// occupied stop is vacated after the first turn. Recheck every turn.
    pub fn projected_route(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        exposure: Option<&[u16]>,
    ) -> Option<&[Arrival]> {
        self.route_with_policy(
            unit,
            Target::Projected(goal, exposure.map(|e| (e, false)), false),
        )
    }

    /// As above, but 0x1001 and 0x9001 may only end on the first unexplored
    /// tile. The exposure flag limits its effect to embarked steps.
    pub fn known_route(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        exposure: Option<(&[u16], bool)>,
    ) -> Option<&[Arrival]> {
        self.route_with_policy(unit, Target::Projected(goal, exposure, true))
    }

    pub(crate) fn projected_safe_route(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        risk: &CivilianDanger,
    ) -> Option<&[Arrival]> {
        let danger = risk.for_goal(goal);
        self.projected_route(unit, goal, Some(&danger))
    }

    /// Formation orders share one weighted search. A restricted route
    /// never leaves explored ground.
    fn route_with_policy(&mut self, unit: UnitId, target: Target<'_>) -> Option<&[Arrival]> {
        self.indexed_reach = false;
        self.last_reach = None;
        self.last_path = None;
        let u = self.own(unit)?;
        let view = if matches!(target, Target::Restricted(..)) {
            NavView::Observed(self.actor)
        } else {
            crate::movement::exploration_view(self.rules, self.state, u)
        };
        if !search::run::<false>(
            self.rules,
            self.state,
            self.runtime,
            &mut self.scratch.nav,
            &mut self.scratch.paths,
            u,
            view,
            target,
            usize::MAX,
        ) {
            return None;
        }
        self.last_path = Some(unit);
        Some(&self.scratch.paths.results)
    }
}
