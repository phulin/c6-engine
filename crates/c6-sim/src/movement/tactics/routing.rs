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
        hint: &[PlotId],
    ) -> Option<&[Arrival]> {
        if goal.index() >= self.state.board().plot_count() {
            return None;
        }
        let u = self.own(unit)?;
        let hint = if hint.last() == Some(&goal)
            && self.state.board().geometry().distance(u.plot, goal) as usize == hint.len()
        {
            hint
        } else {
            &[]
        };
        self.route_with_policy(unit, Target::Projected(goal, exposure, hint))
    }

    fn route_with_policy(&mut self, unit: UnitId, target: Target<'_>) -> Option<&[Arrival]> {
        self.indexed_reach = false;
        self.last_reach = None;
        self.last_path = None;
        let u = self.own(unit)?;
        self.observe();
        if !search::run::<false>(
            self.rules,
            self.state,
            &mut self.scratch.nav,
            &mut self.scratch.paths,
            u,
            NavView::Observed(self.actor),
            target,
            usize::MAX,
        ) {
            return None;
        }
        self.last_path = Some(unit);
        Some(&self.scratch.paths.results)
    }
}
