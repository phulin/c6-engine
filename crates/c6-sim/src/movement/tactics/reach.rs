//! Share the cursor and refill calculation only for the lifetime of a
//! single bound-and-reach operation on one immutable observation.
use super::*;

pub struct ReachPlan<'q, 'a> {
    q: &'q mut SpatialQueries<'a>,
    unit: &'a Unit,
    turns: u8,
    start: Option<search::Start>,
}

impl<'a> SpatialQueries<'a> {
    /// No navigation work occurs until either the bound or stops are requested.
    pub fn prepare_reach(&mut self, id: UnitId, turns: u8) -> Option<ReachPlan<'_, 'a>> {
        if !(1..=2).contains(&turns) {
            return None;
        }
        let unit = self.own(id)?;
        Some(ReachPlan {
            q: self,
            unit,
            turns,
            start: None,
        })
    }
}

impl<'a> ReachPlan<'_, 'a> {
    pub fn bound(&mut self) -> u32 {
        let q = &mut self.q;
        let u = self.unit;
        if self.start.is_none() {
            self.start = search::Start::new(q.rules, q.state, u, NavView::Observed(q.actor));
        }
        let Some(start) = self.start.as_mut() else {
            return 0;
        };
        let cursor = &start.cursor;
        let mut budget = cursor
            .movement
            .max(start.land_remaining.unwrap_or(MovementPoints::ZERO));
        // An over-budget ordinary step is possible only from a fresh pool.
        if !cursor.has_moved
            && cursor.movement == cursor.movement_start
            && !cursor.movement.is_zero()
        {
            budget = budget.max(MovementPoints::ONE);
        }

        let mut total = budget.q8();
        if self.turns == 2 {
            let Some(next) = start.next_budget(q.rules, q.state, u) else {
                return 0;
            };
            total = total.saturating_add(next.q8().max(MovementPoints::ONE.q8()));
        }
        q.observe();
        let nav = &mut q.scratch.nav;
        if nav.prepare_bound(q.rules, q.state, q.actor).is_none() {
            return 0;
        }
        let minimum = nav.minimum_per_hex();
        if nav.has_portals() {
            // A jump can skip the entire approach to the first discounted tile.
            return total
                .checked_div(minimum)
                .unwrap_or(q.state.board().plot_count() as u32);
        }
        nav.step_bound(
            q.state.board().geometry(),
            start.cursor.plot,
            total,
            minimum,
        )
    }

    /// Open the same arrival index as SpatialQueries::reach. A consumed
    /// predecessor chain still requires a fresh search.
    pub fn reach(&mut self) -> &SpatialQueries<'a> {
        if self.q.last_reach != Some((self.unit.id, self.turns.into())) {
            self.q
                .open_reach(self.unit, self.turns, self.start.as_mut());
        } else {
            self.q.indexed_reach = true;
        }
        self.q
    }

    /// Consume only the prepared unit's indexed reach.
    pub fn take_path_to(&mut self, goal: PlotId) -> Option<&[Arrival]> {
        if !self.q.indexed_reach || self.q.last_reach != Some((self.unit.id, self.turns.into())) {
            return None;
        }
        self.q.take_path_to(self.unit.id, goal)
    }
}
