//! A formation retains the visibility flags and turn boundaries of its last
//! operation path. A change of members invalidates that path.
use super::*;
use c6_sim::movement::Arrival;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Route {
    unit: UnitId,
    formation: pending::Formation,
    goal: PlotId,
    plots: Vec<PlotId>,
    unseen: Vec<bool>,
    ends: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Routes(Vec<Route>);

impl Routes {
    pub fn prune(&mut self, v: &PlayerView<'_>) {
        self.0.retain(|r| {
            pending::Formation::current(v, r.unit) == Some(r.formation)
                && v.own_unit(r.unit)
                    .is_some_and(|u| r.plots.last() != Some(&u.plot) && r.plots.contains(&u.plot))
        });
    }

    pub fn ordered<'a>(
        &mut self,
        v: &PlayerView<'_>,
        q: &'a mut SpatialQueries<'_>,
        u: &Unit,
        goal: PlotId,
        policy: MovePolicy<'_>,
    ) -> Option<&'a [Arrival]> {
        self.search(v, q, u, goal, Some(policy))
    }

    pub fn search<'a>(
        &mut self,
        v: &PlayerView<'_>,
        q: &'a mut SpatialQueries<'_>,
        u: &Unit,
        goal: PlotId,
        policy: Option<MovePolicy<'_>>,
    ) -> Option<&'a [Arrival]> {
        let formation = pending::Formation::current(v, u.id)?;
        let slot = self.0.iter().position(|r| r.unit == u.id);
        let mut hint = &[][..];
        let mut retry = None;
        if let Some(i) = slot {
            let r = &self.0[i];
            if formation == r.formation
                && let Some(pos) = r.plots.iter().position(|&p| p == u.plot)
                && pos + 1 < r.plots.len()
            {
                let dest = *r.plots.last()?;
                if *r.unseen.last()? && v.is_visible(dest) {
                    retry = Some(dest);
                } else if r.unseen[pos + 1] {
                    retry = r.ends.iter().find(|&&j| j > pos).map(|&j| r.plots[j]);
                } else if r.goal == goal {
                    hint = &r.plots[pos + 1..];
                }
            }
        }
        let path = q.operation_path(u.id, goal, retry, policy, hint)?;
        let row = Route::record(v, u, formation, goal, path);
        if let Some(i) = slot {
            self.0.swap_remove(i);
        }
        if let Some(row) = row {
            self.0.push(row);
        }
        Some(path)
    }
}

impl Route {
    fn record(
        v: &PlayerView<'_>,
        u: &Unit,
        formation: pending::Formation,
        goal: PlotId,
        path: &[Arrival],
    ) -> Option<Self> {
        if path.last()?.turn == 0 {
            return None;
        }
        let mut r = Self {
            unit: u.id,
            formation,
            goal,
            plots: vec![u.plot],
            unseen: vec![false],
            ends: vec![],
        };
        for (i, a) in path.iter().enumerate() {
            r.plots.push(a.plot);
            r.unseen.push(!v.is_visible(a.plot));
            if path.get(i + 1).is_none_or(|b| b.turn != a.turn) {
                r.ends.push(i + 1);
            }
        }
        Some(r)
    }
}
