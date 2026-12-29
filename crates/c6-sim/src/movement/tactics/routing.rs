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
    /// Direct portal crossing under the actor's remembered terrain and
    /// detected occupants. Execution still validates the actual exit.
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
        self.observe();
        let nav = &mut self.scratch.nav;
        if nav
            .prepare(
                self.rules,
                self.state,
                self.actor,
                NavView::Observed(self.actor),
            )
            .is_none()
            || !nav.portals(cursor.plot).contains(&to)
        {
            return false;
        }
        let Some(profile) = UnitMoveProfile::new(self.rules, self.state, u) else {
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
            self.observe();
            let nav = &mut self.scratch.nav;
            nav.prepare(
                self.rules,
                self.state,
                self.actor,
                NavView::Observed(self.actor),
            )?;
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

    /// Plan under the move order's future-blocker allowance. Only stops
    /// on turn zero can be issued now. Recheck all future steps next turn.
    /// This never consults or populates unrestricted exhaustion results.
    pub fn projected_route(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        exposure: Option<(&[u16], bool)>,
        _hint: &[PlotId],
    ) -> Option<&[Arrival]> {
        // A geometric hint cannot certify a weighted route or its ties.
        self.route_with_policy(unit, Target::Projected(goal, exposure, None))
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
        self.observe();
        if !search::run::<true>(
            self.rules,
            self.state,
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
        self.observe();
        if !search::run::<true>(
            self.rules,
            self.state,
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
            &mut Navigation::default(),
            &mut self.scratch.paths,
            u,
            crate::movement::exploration_view(self.rules, self.state, u),
            Target::MoveTo(goal, None),
            usize::MAX,
        )
    }

    /// Formation MoveTo(0) uses the weighted queue with the live movement
    /// balance, without an attack or future-blocker exemption. Unknown
    /// plots use the same formation domain assumptions as the order.
    pub fn ordered_route(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.route_with_policy(unit, Target::MoveTo(goal, None))
    }

    /// Attack-enabled MoveTo. Only the visible destination can be entered
    /// through a hostile formation. The final edge still needs a live attack.
    pub fn attack_route(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        let player = self.state.players().get(self.actor)?;
        if goal.index() >= self.state.board().plot_count() || !player.visible.contains(goal.index())
        {
            return None;
        }
        self.route_with_policy(unit, Target::Attack(goal, self.runtime, false))
    }

    // The issued destination was visible. A refreshed first-turn stop
    // need not be visible and cannot grant sight of hidden occupants.
    pub(crate) fn attack_leg(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.route_with_policy(unit, Target::Attack(goal, self.runtime, true))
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

    /// Formation exploration (0x40). Unknown terrain uses the actor's
    /// exploration assumptions, never the actual tiles.
    pub fn exploration_route(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        avoid_enemy_territory: bool,
        ignore_future_blockers: bool,
    ) -> Option<&[Arrival]> {
        self.exploration_path(
            unit,
            goal,
            avoid_enemy_territory,
            ignore_future_blockers,
            false,
        )
    }

    // The issued 0x40 order prices the first step into unexplored
    // terrain and checks stack conflicts at stops on known ground.
    // The public route preview uses only the player's memory.
    pub(crate) fn exploration_leg(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        ignore_future_blockers: bool,
    ) -> Option<&[Arrival]> {
        self.exploration_path(unit, goal, false, ignore_future_blockers, true)
    }

    fn exploration_path(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        avoid_enemy_territory: bool,
        ignore_future_blockers: bool,
        issued: bool,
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
            Target::Explore(
                goal,
                avoid_enemy_territory,
                ignore_future_blockers,
                danger.as_deref(),
                issued.then_some(self.runtime),
            ),
        )
    }

    /// MoveTo with XP2 flag 0x1000 can cross unknown terrain and consider
    /// a currently occupied destination after the first turn.
    pub fn projected_move_to(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.route_with_view(unit, Target::Projected(goal, None, None), true)
    }

    // Only the simulator executing the order can price the first unknown step.
    pub(crate) fn projected_leg(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.route_with_view(unit, Target::ProjectedLeg(goal, self.runtime, None), true)
    }

    // An issued 0x9001 route may end on the first unrevealed tile.
    // It also checks live stacking when pricing stops, unlike previews.
    pub(crate) fn known_move_to(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        exposure: (&[u16], bool),
    ) -> Option<&[Arrival]> {
        self.route_with_view(
            unit,
            Target::Projected(goal, Some(exposure), Some(self.runtime)),
            true,
        )
    }

    pub(crate) fn projected_safe_move_to(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        risk: &CivilianDanger,
    ) -> Option<&[Arrival]> {
        let mut danger = risk.levels.clone();
        // Standard 46, 163584. The warrior protecting the builder's route
        // has left. The threat map still reflects the start of the turn.
        for &plot in &risk.guarded {
            if !self.runtime.units_at(plot).any(|id| {
                self.state
                    .units()
                    .get(id)
                    .is_some_and(|u| u.owner == self.actor && self.rules.unit(u.kind).is_combat())
            }) {
                danger[plot.index()] = 1;
            }
        }
        self.route_with_view(
            unit,
            Target::ProjectedLeg(goal, self.runtime, Some(&danger)),
            true,
        )
    }

    fn route_with_policy(&mut self, unit: UnitId, target: Target<'_>) -> Option<&[Arrival]> {
        self.route_with_view(unit, target, false)
    }

    fn route_with_view(
        &mut self,
        unit: UnitId,
        target: Target<'_>,
        allow_unknown: bool,
    ) -> Option<&[Arrival]> {
        self.indexed_reach = false;
        self.last_reach = None;
        self.last_path = None;
        let u = self.own(unit)?;
        self.observe();
        // Never overwrite the journal-backed observed batch with
        // assumed terrain while looking beyond the current frontier.
        let mut exploration;
        // A visible goal can lie beyond an unexplored intermediate.
        // PathValid restricts terrain entry only on revealed tiles.
        let (nav, view) = if allow_unknown
            || matches!(
                target,
                Target::Explore(..) | Target::Attack(..) | Target::MoveTo(..)
            ) {
            exploration = Navigation::default();
            let view = crate::movement::exploration_view(self.rules, self.state, u);
            // An issued barbarian exploration order pays city control on
            // either side of the frontier (Standard seed 45, 89000).
            // Keep the live projection local to this order.
            if matches!(target, Target::Explore(.., Some(_)))
                && self.state.players().get(self.actor)?.kind == c6_state::PlayerKind::Barbarian
            {
                exploration.prepare(self.rules, self.state, self.actor, view)?;
                exploration.add_city_control(self.state, None);
            }
            (&mut exploration, view)
        } else {
            (&mut self.scratch.nav, NavView::Observed(self.actor))
        };
        if !search::run::<false>(
            self.rules,
            self.state,
            nav,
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
