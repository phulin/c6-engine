//! XP2 Homeland exploration for the units assigned by CreateScouts.
//! A pass chooses all destinations before executing any of the moves.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Exploration {
    pass: u8,
    forbidden: Vec<PlotId>,
}

#[derive(Default)]
struct Outlook {
    new: u32,
    unseen: u32,
    road: bool,
}

fn outlook(v: &PlayerView<'_>, unit: UnitId, p: PlotId) -> Outlook {
    let mut result = Outlook::default();
    v.projected_sight(unit, p, |tile| {
        if !v.is_visible(tile) {
            result.unseen += 1;
        }
        if let Some(m) = v.remembered_plot(tile) {
            result.road |= m.route != c6_core::RouteTier::None;
        } else {
            result.new += 1;
        }
    });
    if v.is_visible_village(p) {
        // The hut shortcut is only an objective for major players.
        result.new = 0;
        result.road = false;
    }
    result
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
    let mut best = None;
    let mut fallback = None;
    let mut unexplored = 0;
    let mut unseen = 0;
    let mut road = false;
    for a in q.reach(u.id, 1) {
        if !a.can_stop || !valid(a.plot) {
            continue;
        }
        let score = outlook(v, u.id, a.plot);
        // The first road seen through a productive destination overrides
        // the previous maximum. A larger later count still wins.
        if (!road && score.road && score.new > 0) || score.new > unexplored {
            best = Some(a.plot);
            unexplored = score.new;
            road |= score.road;
        }
        if fallback.is_none() || score.unseen > unseen {
            fallback = Some(a.plot);
            unseen = score.unseen;
        }
    }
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
            || self.activation.exploration.pass >= 3
        {
            return false;
        }
        let eligible = |state: &MinorSeat, u: &Unit| {
            !u.movement.is_zero()
                && u.hp >= Unit::MAX_HP / 2
                && state.activation.available(u.id)
                && matches!(
                    TacticalOrder::for_unit(v, &state.operations, u.id),
                    Some(Scout { report: None, .. })
                )
        };
        if !v.owned_units().any(|(_, u)| eligible(self, u)) {
            return false;
        }
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let danger = q.take_observed_influence();
        let occupied = v
            .owned_units()
            .map(|(_, u)| u.plot)
            .chain(v.iter_visible_foreign_units().map(|u| u.plot))
            .collect::<Vec<_>>();
        let mut reserved = std::mem::take(&mut self.activation.exploration);
        for (id, u) in v.owned_units() {
            if !eligible(self, u) || reserved.pass != 0 && q.in_enemy_zone_of_control(id) {
                continue;
            }
            let goal = destination(
                v,
                u,
                &mut q,
                &mut self.routes,
                &reserved,
                &danger,
                &occupied,
            );
            reserved.forbidden.push(u.plot);
            if let Some(to) = goal
                && let Some(path) = q.take_path_to(id, to)
            {
                self.activation
                    .queue_arrivals(v, u, path, &mut reserved.forbidden);
            }
        }
        *scratch = q.into_scratch(Some(danger));
        let queued = !self.activation.steps.is_empty();
        reserved.pass = if queued { reserved.pass + 1 } else { 3 };
        self.activation.exploration = reserved;
        self.finish_batch();
        queued
    }
}
