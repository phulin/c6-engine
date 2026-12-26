//! One observed movement batch per activation. Re-evaluate attacks against
//! the live view between orders, including after a unit changes position.
use c6_sim::{CombatOrder, MovementOrder, UnitOrder};
mod attacks;
mod field;
pub(super) use attacks::defensive_strike;
mod captives;
pub use captives::Captive;
mod expedition;
mod exploration;
mod operations;
mod protection;
mod rampage;
mod routes;
pub(crate) mod workers;
use super::{NpcAiState, NpcOperation::*};
use c6_core::{PlayerId, PlotId, Rng, UnitId};
use c6_rules::{AttackMode, Domain};
use c6_sim::{
    Command,
    combat::CombatTarget,
    movement::{Arrival, SpatialQueries, SpatialScratch},
};
use c6_state::{StandingOrder, Unit};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activation {
    pub(super) key: Option<(u32, PlayerId)>,
    pub(super) planned: bool,
    // Reversed for pop(). A step is valid only from its expected origin.
    steps: Vec<(UnitId, PlotId, PlotId)>,
    // Sparse routes keyed by the number of steps left after popping.
    #[serde(default)]
    transits: Vec<(usize, Vec<PlotId>)>,
    done: Vec<UnitId>,
    #[serde(default)]
    sheltered: Vec<PlotId>,
    #[serde(default)]
    workers: Vec<workers::Contract>,
    #[serde(default)]
    pub(super) districts: Vec<super::production::DistrictGoal>,
    #[serde(default)]
    rampage_complete: bool,
    #[serde(default)]
    follow_up: Option<(UnitId, PlotId, AttackMode)>,
    #[serde(default)]
    occupation: Option<(UnitId, UnitId)>,
    #[serde(default)]
    routes: routes::Routes,
    #[serde(default)]
    volley: attacks::Volley,
    #[serde(default)]
    exploration: exploration::Exploration,
    #[serde(default)]
    coastal_follow_up: Option<(UnitId, PlotId)>,
    #[serde(default)]
    scout_shelter: Option<(UnitId, PlotId)>,
    #[serde(default)]
    retreat: Option<(UnitId, PlotId)>,
    #[serde(default)]
    field_orders: attacks::FieldOrders,
}

impl Activation {
    pub(super) fn replan(&mut self) {
        self.planned = false;
        self.steps.clear();
        self.transits.clear();
        self.volley = Default::default();
    }
    pub(super) fn available(&self, id: UnitId) -> bool {
        !self.done.contains(&id)
    }
    pub(super) fn reset(&mut self, key: (u32, PlayerId)) {
        self.key = Some(key);
        self.replan();
        self.done.clear();
        self.sheltered.clear();
        self.exploration.reset();
        self.scout_shelter = None;
        self.retreat = None;
        self.coastal_follow_up = None;
        self.field_orders = Default::default();
        self.rampage_complete = false;
        self.follow_up = None;
        self.occupation = None;
    }
}

/// Only cache geometric exclusions. Recheck every in-range attack so HP,
/// sight, flanking, support and promotion changes always use the live view.
#[derive(Debug, Default)]
pub(super) struct Targets {
    shape: (u16, u16, bool),
    plots: Vec<PlotId>,
    enemies: Vec<c6_view::VisibleUnit>,
    nearest: Vec<u32>,
    orders: Vec<usize>,
    influence: Vec<u16>,
}

impl Targets {
    // Operation membership is stable until the activation is replanned.
    // This derived index is also rebuilt on a mid-activation restore.
    fn index_orders(&mut self, v: &PlayerView<'_>, ops: &[super::NpcOperation]) {
        self.orders.clear();
        let Some(last) = v.player().units.iter().map(|id| id.index()).max() else {
            return;
        };
        self.orders.resize(last + 1, usize::MAX);
        for (index, op) in ops.iter().enumerate().rev() {
            for id in op.members() {
                if let Some(slot) = self.orders.get_mut(id.index()) {
                    *slot = index;
                }
            }
        }
    }

    fn refresh(&mut self, v: &PlayerView<'_>) {
        let shape = (v.map_width(), v.map_height(), v.wraps_x());
        let mut changed = self.shape != shape;
        self.shape = shape;
        let mut count = 0;
        // Religious enemies can be targets even during peace.
        self.enemies.clear();
        let units = v.iter_visible_foreign_units().map(|u| {
            if v.is_at_war(u.owner) {
                self.enemies.push(u);
            }
            u.plot
        });
        for p in units.chain(
            v.iter_visible_foreign_cities()
                .filter(|c| v.is_at_war(c.owner))
                .map(|c| c.plot),
        ) {
            if let Some(old) = self.plots.get_mut(count) {
                changed |= *old != p;
                *old = p;
            } else {
                self.plots.push(p);
                changed = true;
            }
            count += 1;
        }
        if changed || count != self.plots.len() {
            self.plots.truncate(count);
            self.nearest.clear();
            self.nearest.resize(v.plot_count(), u32::MAX);
        }
    }

    fn in_range(&mut self, v: &PlayerView<'_>, u: &Unit) -> bool {
        if self.plots.is_empty() || u.attacks_remaining == 0 {
            return false;
        }
        let distance = &mut self.nearest[u.plot.index()];
        if *distance == u32::MAX {
            *distance = self
                .plots
                .iter()
                .map(|&p| v.distance(u.plot, p))
                .min()
                .unwrap_or(u32::MAX);
        }
        *distance <= 1
            || [AttackMode::Ranged, AttackMode::Bombard]
                .into_iter()
                .any(|mode| v.attack_range(u.id, mode).is_some_and(|r| r >= *distance))
    }
}

impl NpcAiState {
    pub(super) fn tactics(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Command {
        if !self.activation.planned || targets.orders.is_empty() {
            targets.index_orders(v, &self.operations);
        }
        targets.refresh(v);
        if !self.activation.rampage_complete
            && v.player().kind == c6_state::PlayerKind::Barbarian
            && let Some(command) = self.activation.rampage(v, targets, scratch)
        {
            return command;
        }
        if let Some((unit, plot)) = self.activation.coastal_follow_up.take()
            && v.iter_coastal_raid_targets(unit).any(|p| p == plot)
        {
            return Command::Combat(CombatOrder::CoastalRaid { unit, plot });
        }
        if let Some(command) = self.choose_action(v, targets, scratch) {
            return command;
        }
        if v.player().kind == c6_state::PlayerKind::CityState
            && let Some(command) = self.activation.choose_worker(v, scratch)
        {
            return command;
        }
        if !self.activation.planned {
            if let Some(cmd) = self.plan_moves(v, rng, scratch, targets) {
                return cmd;
            }
            self.activation.planned = true;
        }
        loop {
            while let Some((unit, from, to)) = self.activation.steps.pop() {
                let route = self
                    .activation
                    .transits
                    .last()
                    .is_some_and(|(n, _)| *n == self.activation.steps.len())
                    .then(|| self.activation.transits.pop())
                    .flatten();
                if self.activation.done.contains(&unit)
                    || !v
                        .own_unit(unit)
                        .is_some_and(|u| u.plot == from && !u.movement.is_zero())
                {
                    continue;
                }
                if let Some((_, via)) = route {
                    return Command::Movement(MovementOrder::MoveVia {
                        unit,
                        via,
                        destination: to,
                    });
                }
                if v.distance(from, to) == 1 {
                    if v.can_step(unit, to) {
                        return Command::Movement(MovementOrder::MoveUnit { unit, to });
                    }
                } else {
                    // Legacy snapshots did not store the transit path.
                    return Command::Movement(MovementOrder::MoveTo {
                        unit,
                        destination: to,
                    });
                }
            }
            if !self.explore(v, scratch, targets) {
                break;
            }
        }
        for (unit, u) in v.owned_units() {
            if !u.movement.is_zero()
                && !u.has_moved
                && !self.activation.done.contains(&unit)
                && u.standing_order != StandingOrder::Fortify
                && v.rules().unit(u.kind).is_combat()
            {
                self.activation.done.push(unit);
                return Command::Movement(MovementOrder::FortifyUnit { unit });
            }
        }
        Command::EndTurn
    }

    fn plan_moves(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        self.activation.routes.prune(v);
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        if let Some(cmd) = self.arrival_command(v, &mut q) {
            *scratch = q.into_scratch(None);
            return Some(cmd);
        }
        q.observed_influence_into(&mut targets.influence);
        let mut reserved = Vec::new();
        self.plan_expeditions(v, &mut q, &mut reserved);
        for (id, u) in v.owned_units() {
            let def = v.rules().unit(u.kind);
            if u.movement.is_zero()
                || self.activation.done.contains(&id)
                || (v.player().kind == c6_state::PlayerKind::CityState
                    && u.kind == v.stock_ids().builder)
                || def.domain == Domain::Air
                || (!def.is_combat() && !def.flags.can_improve)
            {
                continue;
            }
            let order = targets
                .orders
                .get(id.index())
                .and_then(|&i| self.operations.get(i));
            if matches!(
                order,
                Some(Scout { .. } | RaidCity { .. } | FreeCityAssault { .. })
            ) {
                continue;
            }
            let home = match order {
                Some(
                    DefendHome { home_plot, .. }
                    | Garrison { home_plot, .. }
                    | Relief { home_plot, .. },
                ) => Some(*home_plot),
                _ => None,
            };
            if def.is_combat() && home == Some(u.plot) {
                continue;
            }
            let risk = &targets.influence;
            let goal = if def.flags.can_improve {
                q.reach(id, 1)
                    .iter()
                    .map(|a| a.plot)
                    .filter(|p| !reserved.contains(p))
                    .filter(|&p| {
                        risk[p.index()] == 0
                            && v.remembered_plot(p).is_some_and(|m| {
                                m.owner() == Some(v.actor())
                                    && m.improvement.is_none()
                                    && m.district_kind.is_none()
                                    && !m.terrain.is_water()
                            })
                    })
                    .max_by_key(|&p| {
                        (
                            v.remembered_plot(p).unwrap().resource.is_some(),
                            rng.below(256),
                        )
                    })
            } else if v.player().kind == c6_state::PlayerKind::CityState
                && u.hp < Unit::MAX_HP
                && !u.embarked
                && risk[u.plot.index()] == 0
            {
                if def.domain != Domain::Sea
                    || v.remembered_plot(u.plot)
                        .is_some_and(|m| m.owner() == Some(v.actor()))
                {
                    continue;
                }
                v.owned_cities()
                    .min_by_key(|(_, c)| v.distance(c.plot, u.plot))
                    .and_then(|(_, c)| q.route(id, c.plot))
                    .and_then(|path| {
                        path.iter()
                            .rev()
                            .find(|a| a.turn == 0 && a.can_stop && !reserved.contains(&a.plot))
                    })
                    .map(|a| a.plot)
            } else if let Some(Relief { threat, .. }) = order {
                approach(
                    &mut self.activation.routes,
                    v,
                    &mut q,
                    u,
                    *threat,
                    &reserved,
                )
            } else if let Some(Garrison { home_plot, .. }) = order {
                approach(
                    &mut self.activation.routes,
                    v,
                    &mut q,
                    u,
                    *home_plot,
                    &reserved,
                )
            } else {
                field::chase(v, &mut q, u, targets, &reserved)
                    .or_else(|| field::wander(v, &mut q, u, targets, &reserved, rng))
            };
            if let Some(to) = goal {
                self.queue_path(v, &mut q, u, to, &mut reserved);
            }
        }
        *scratch = q.into_scratch(None);
        self.finish_batch();
        None
    }
    fn finish_batch(&mut self) {
        self.activation.steps.reverse();
        let n = self.activation.steps.len();
        for (index, _) in &mut self.activation.transits {
            *index = n - 1 - *index;
        }
        self.activation.transits.reverse();
    }
    fn queue_path(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        u: &Unit,
        to: PlotId,
        reserved: &mut Vec<PlotId>,
    ) {
        let id = u.id;
        let mut from = u.plot;
        if v.distance(from, to) == 1 && v.can_step(id, to) {
            self.activation.steps.push((id, from, to));
            from = to;
        } else if let Some(path) = q.take_path_to(id, to) {
            let mut via = Vec::new();
            for a in path.iter().take_while(|a| a.turn == 0) {
                if !a.can_stop {
                    via.push(a.plot);
                    continue;
                }
                if !via.is_empty() || a.tunnel {
                    self.activation
                        .transits
                        .push((self.activation.steps.len(), std::mem::take(&mut via)));
                }
                self.activation.steps.push((id, from, a.plot));
                from = a.plot;
            }
        }
        if from != u.plot {
            reserved.push(from);
        }
    }
}

// An enemy city or a friendly camp guard can occupy the objective. Stop
// beside it, preserving any movement needed for an attack or a report.
fn approach(
    routes: &mut routes::Routes,
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    target: PlotId,
    reserved: &[PlotId],
) -> Option<PlotId> {
    if v.distance(u.plot, target) <= 1 {
        return None;
    }
    let mut ring = v.neighbors(target);
    ring.sort_unstable_by_key(|&p| {
        if p.is_none() {
            u32::MAX
        } else {
            v.distance(u.plot, p)
        }
    });
    ring.into_iter()
        .filter(|p| p.is_some() && v.is_discovered(*p))
        .find_map(|p| {
            routes
                .path(q, u, Some(p))?
                .iter()
                .rev()
                .find(|a| a.turn == 0 && a.can_stop && !reserved.contains(&a.plot))
                .map(|a| a.plot)
        })
}
fn movement(v: &PlayerView<'_>, u: &Unit, path: &[Arrival]) -> Option<Command> {
    let last = path.iter().rposition(|a| a.turn == 0 && a.can_stop)?;
    let to = path[last].plot;
    let unit = u.id;
    if last == 0 && v.can_step(unit, to) {
        return Some(Command::Movement(MovementOrder::MoveUnit { unit, to }));
    }
    Some(Command::Movement(MovementOrder::MoveVia {
        unit,
        via: path[..last].iter().map(|a| a.plot).collect(),
        destination: to,
    }))
}
