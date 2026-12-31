//! XP2 Homeland exploration for the units assigned by CreateScouts.
//! A pass chooses all destinations before executing any of the moves.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Exploration {
    pass: u8,
    forbidden: Vec<PlotId>,
}

fn destination(
    v: &PlayerView<'_>,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
    routes: &mut routes::Routes,
    pass: &Exploration,
    danger: &[u16],
    occupied: &[PlotId],
) -> Option<PlotId> {
    let valid = |p: PlotId| {
        p != u.plot
            && danger[p.index()] == 0
            && !pass.forbidden.contains(&p)
            && !occupied.contains(&p)
            && v.storms_at(p).next().is_none()
            && v.remembered_plot(p)
                .is_some_and(|m| m.owner().is_none_or(|o| o == v.actor()))
    };
    let mut choices = c6_sim::movement::exploration::Outlook::default();
    q.barbarian_scout_outlooks(u.id, |p, fresh, unseen, road| {
        if valid(p) {
            if v.scout_village(p) {
                choices.consider(p, 0, unseen, false);
            } else {
                choices.consider(p, fresh, unseen, road);
            }
        }
    });
    let (best, fallback) = choices.choices();
    if best.is_some() || pass.pass != 0 {
        return best
            .and_then(|goal| routes.ordered(q, u, goal, MovePolicy::explore(v.turn() < 1, false)))
            .and_then(|path| {
                path.iter()
                    .rev()
                    .find(|a| a.turn == 0 && a.can_stop && valid(a.plot))
            })
            .map(|a| a.plot);
    }
    if let Some(stop) = q.barbarian_scout_regional_stop(u.id).filter(|&p| valid(p)) {
        return Some(stop);
    }
    fallback
        .and_then(|goal| routes.ordered(q, u, goal, MovePolicy::explore(v.turn() < 1, false)))
        .and_then(|path| {
            path.iter()
                .rev()
                .find(|a| a.turn == 0 && a.can_stop && valid(a.plot))
        })
        .map(|a| a.plot)
}

impl MinorSeat {
    pub(super) fn explore(&mut self, v: &PlayerView<'_>, scratch: &mut SpatialScratch) -> bool {
        if v.player().kind != c6_sim::state::PlayerKind::Barbarian
            || self
                .activation
                .movement()
                .exploration
                .as_ref()
                .is_some_and(|p| p.pass >= 3)
        {
            return false;
        }
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let eligible = |state: &MinorSeat, u: &Unit, q: &mut SpatialQueries<'_>| {
            state.activation.available(u.id)
                && q.can_explore_with_scout(u.id)
                && !u
                    .tribe
                    .and_then(|id| v.own_tribe(id))
                    .is_some_and(|t| t.last_delivery == Some(v.turn()))
                && matches!(
                    TacticalOrder::for_unit(v, &state.operations, u.id),
                    Some(Scout { .. })
                )
        };
        if !v
            .units_in_slot_order()
            .any(|(_, u)| eligible(self, u, &mut q))
        {
            *scratch = q.into_scratch(None);
            return false;
        }
        let occupied = v
            .owned_units()
            .filter(|(_, u)| v.rules().unit(u.kind).on_primary_layer())
            .map(|(_, u)| u.plot)
            .chain(
                v.iter_visible_foreign_units()
                    .filter(|u| v.rules().unit(u.kind).on_primary_layer())
                    .map(|u| u.plot),
            )
            .collect::<Vec<_>>();
        let mut reserved = self
            .activation
            .movement()
            .exploration
            .take()
            .unwrap_or_default();
        for (id, u) in v.units_in_slot_order() {
            if !eligible(self, u, &mut q) || reserved.pass != 0 && q.in_enemy_zone_of_control(id) {
                continue;
            }
            let danger = &self.activation.scout_danger;
            let goal = destination(v, u, &mut q, &mut self.routes, &reserved, danger, &occupied);
            reserved.forbidden.push(u.plot);
            if let Some(to) = goal
                && let Some(path) = q.take_path_to(id, to)
            {
                self.activation
                    .queue_arrivals(v, u, path, &mut reserved.forbidden);
            }
        }
        *scratch = q.into_scratch(None);
        let queued = !self.activation.steps().is_empty();
        reserved.pass = if queued { reserved.pass + 1 } else { 3 };
        self.activation.movement().exploration = Some(reserved);
        self.finish_batch();
        queued
    }
}
