//! Multi-turn NPC route hints are part of the external planner snapshot.
//! A hint may choose between equally good paths. GameState never holds it.
use super::*;
use c6_sim::movement::Arrival;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Route {
    owner: PlayerId,
    unit: UnitId,
    goal: Option<PlotId>,
    plots: Vec<PlotId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Routes(Vec<Route>);

impl Routes {
    pub fn prune(&mut self, v: &PlayerView<'_>) {
        self.0.retain(|r| {
            r.owner != v.actor()
                || v.own_unit(r.unit)
                    .is_some_and(|u| r.plots.last() != Some(&u.plot) && r.plots.contains(&u.plot))
        });
    }

    pub fn path<'a>(
        &mut self,
        q: &'a mut SpatialQueries<'_>,
        u: &Unit,
        goal: Option<PlotId>,
    ) -> Option<&'a [Arrival]> {
        let slot = self
            .0
            .iter()
            .position(|r| r.unit == u.id && r.owner == u.owner);
        let hint = slot
            .map(|i| &self.0[i])
            .filter(|r| r.goal == goal)
            .and_then(|r| {
                r.plots
                    .iter()
                    .position(|&p| p == u.plot)
                    .map(|i| &r.plots[i + 1..])
            })
            .unwrap_or_default();
        let path = q.route_with_hint(u.id, goal, hint)?;
        if path.last().is_some_and(|a| a.turn > 0) {
            let i = slot.unwrap_or_else(|| {
                let index = self.0.len();
                self.0.push(Route {
                    owner: u.owner,
                    unit: u.id,
                    goal,
                    plots: Vec::with_capacity(path.len() + 1),
                });
                index
            });
            let route = &mut self.0[i];
            route.goal = goal;
            route.plots.clear();
            route.plots.push(u.plot);
            route.plots.extend(path.iter().map(|a| a.plot));
        } else if let Some(i) = slot {
            self.0.swap_remove(i);
        }
        Some(path)
    }
}
