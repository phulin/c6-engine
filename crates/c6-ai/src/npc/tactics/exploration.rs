//! XP2 Homeland exploration for the units assigned by CreateScouts.
//! A pass chooses all destinations before executing any of the moves.
use super::*;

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
    danger: &c6_core::BitSet,
    occupied: &[PlotId],
) -> Option<PlotId> {
    let valid = |p: PlotId| {
        p != u.plot
            && !danger.contains(p.index())
            && !pass.forbidden.contains(&p)
            && !occupied.contains(&p)
            && v.storms_at(p).next().is_none()
            && v.remembered_plot(p)
                .is_some_and(|m| m.owner().is_none_or(|o| o == v.actor()))
    };
    let mut choices = c6_sim::movement::exploration::Outlook::default();
    q.barbarian_scout_outlooks(u.id, |p, fresh, unseen, road| {
        if valid(p) {
            if v.is_visible_goody(p) {
                choices.consider(p, 0, unseen, false);
            } else {
                choices.consider(p, fresh, unseen, road);
            }
        }
    });
    let (best, fallback) = choices.choices();
    if best.is_some() || pass.pass != 0 {
        return best
            .and_then(|goal| routes.explore(q, v, u, goal))
            .and_then(|path| {
                path.iter()
                    .rev()
                    .find(|a| a.turn == 0 && a.can_stop && valid(a.plot))
            })
            .map(|a| a.plot);
    }
    // Homeland breaks ties between unrevealed targets by ascending map
    // index, not movement cost. Use known staging plots: region membership,
    // occupancy and passability of the hidden hex are not observations.
    let sea = v.rules().unit(u.kind).domain == Domain::Sea;
    let closest = q
        .observed_boundary()
        .filter(|&p| {
            v.remembered_plot(p)
                .is_some_and(|m| m.terrain.is_water() == sea)
        })
        .flat_map(|p| v.neighbors(p))
        .filter(|p| p.is_some() && !v.is_discovered(*p))
        .min_by_key(|&p| (v.distance(u.plot, p), p));
    if let Some(target) = closest {
        let mut approaches = v.neighbors(target);
        approaches.sort_by_key(|&p| {
            if p.is_some() {
                v.distance(u.plot, p)
            } else {
                u32::MAX
            }
        });
        for p in approaches {
            if p.is_none() || !v.is_discovered(p) || !valid(p) {
                continue;
            }
            if let Some(to) = routes.explore(q, v, u, p).and_then(|path| {
                path.iter()
                    .rev()
                    .find(|a| a.turn == 0 && a.can_stop && valid(a.plot))
            }) {
                return Some(to.plot);
            }
        }
        // If the nearest unexplored plot is across an impassable boundary,
        // retain the observed reachable-frontier search.
        if let Some(to) = routes.path(q, u, None).and_then(|path| {
            path.iter()
                .rev()
                .find(|a| a.turn == 0 && a.can_stop && valid(a.plot))
        }) {
            return Some(to.plot);
        }
    }
    fallback
        .and_then(|goal| routes.explore(q, v, u, goal))
        .and_then(|path| {
            path.iter()
                .rev()
                .find(|a| a.turn == 0 && a.can_stop && valid(a.plot))
        })
        .map(|a| a.plot)
}

impl MinorSeat {
    pub(super) fn explore(&mut self, v: &PlayerView<'_>, scratch: &mut SpatialScratch) -> bool {
        if v.player().kind != c6_state::PlayerKind::Barbarian
            || self
                .activation
                .movement()
                .exploration
                .as_ref()
                .is_some_and(|p| p.pass >= 3)
        {
            return false;
        }
        let eligible = |state: &MinorSeat, u: &Unit| {
            !u.movement.is_zero()
                && u.hp >= Unit::MAX_HP / 2
                && state.activation.available(u.id)
                && !u
                    .tribe
                    .and_then(|id| v.own_tribe(id))
                    .is_some_and(|t| t.last_delivery == Some(v.turn()))
                && matches!(
                    TacticalOrder::for_unit(v, &state.operations, u.id),
                    Some(Scout { report: None, .. })
                )
        };
        if !v.units_in_slot_order().any(|(_, u)| eligible(self, u)) {
            return false;
        }
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let occupied = v
            .owned_units()
            .map(|(_, u)| u.plot)
            .chain(v.iter_visible_foreign_units().map(|u| u.plot))
            .collect::<Vec<_>>();
        let mut reserved = self
            .activation
            .movement()
            .exploration
            .take()
            .unwrap_or_default();
        for (id, u) in v.units_in_slot_order() {
            if !eligible(self, u) || reserved.pass != 0 && q.in_enemy_zone_of_control(id) {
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
