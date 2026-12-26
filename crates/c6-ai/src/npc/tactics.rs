//! One observed movement batch per activation. Re-evaluate attacks against
//! the live view between orders, including after a unit changes position.
use c6_sim::{CombatOrder, MovementOrder, UnitOrder};
mod rampage;
mod routes;
use super::{NpcAiState, NpcOperation::*};
use c6_core::{PlayerId, PlotId, Rng, UnitId};
use c6_rules::{AttackMode, Domain, PlunderKind};
use c6_sim::{
    Command,
    combat::CombatTarget,
    movement::{SpatialQueries, SpatialScratch},
};
use c6_state::{StandingOrder, Unit};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activation {
    pub(super) key: Option<(u32, PlayerId)>,
    planned: bool,
    // Reversed for pop(). A step is valid only from its expected origin.
    steps: Vec<(UnitId, PlotId, PlotId)>,
    // Sparse routes keyed by the number of steps left after popping.
    #[serde(default)]
    transits: Vec<(usize, Vec<PlotId>)>,
    done: Vec<UnitId>,
    #[serde(default)]
    rampage_complete: bool,
    #[serde(default)]
    follow_up: Option<(UnitId, PlotId, AttackMode)>,
    #[serde(default)]
    occupation: Option<(UnitId, UnitId)>,
    #[serde(default)]
    routes: routes::Routes,
}

impl Activation {
    pub(super) fn replan(&mut self) {
        self.planned = false;
        self.steps.clear();
        self.transits.clear();
    }
    pub(super) fn available(&self, id: UnitId) -> bool {
        !self.done.contains(&id)
    }
    pub(super) fn reset(&mut self, key: (u32, PlayerId)) {
        self.key = Some(key);
        self.replan();
        self.done.clear();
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
            let members = match op {
                Scout { unit, .. } => std::slice::from_ref(unit),
                RaidCity { units, .. } | DefendHome { units, .. } => units.as_slice(),
            };
            for id in members {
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
        let mut best = None;
        let mut priority = i32::MIN;
        for (id, u) in v.owned_units() {
            if u.movement.is_zero() || self.activation.done.contains(&id) {
                continue;
            }
            let def = v.rules().unit(u.kind);
            if def.flags.can_improve
                && let Some(&improvement) = v.legal_improvements(id).first()
            {
                self.activation.done.push(id);
                return Command::Unit(UnitOrder::ImproveTile {
                    builder: id,
                    improvement,
                });
            }
            let order = targets
                .orders
                .get(id.index())
                .and_then(|&i| self.operations.get(i));
            if !def.is_combat() || matches!(order, Some(Scout { .. })) {
                continue;
            }
            if let Some(promotion) = v.iter_legal_promotions(id).next() {
                self.activation.done.push(id);
                return Command::Unit(UnitOrder::PromoteUnit {
                    unit: id,
                    promotion,
                });
            }
            if let Some(RaidCity {
                target_city, phase, ..
            }) = order
                && phase.pillages()
                && def.bombard == 0
                && u.escort.is_none()
                && v.visible_owning_city(u.plot) == Some(*target_city)
                && v.can_pillage(id)
            {
                self.activation.done.push(id);
                return Command::Combat(CombatOrder::Pillage { unit: id });
            }
            if !targets.in_range(v, u) {
                continue;
            }
            let eligible = |plan: &c6_sim::combat::AttackPlan| match order {
                Some(DefendHome { home_plot, .. }) => {
                    !matches!(plan.target, CombatTarget::City(_))
                        && v.distance(*home_plot, plan.target_plot) <= 4
                }
                Some(RaidCity {
                    phase, target_plot, ..
                }) if matches!(plan.target, CombatTarget::City(_)) => {
                    *target_plot == plan.target_plot
                        && phase.attacks_city(u.tribe.and_then(|i| v.own_tribe(i)))
                }
                _ => true,
            };
            for attack in v.iter_attacks_matching(id, eligible) {
                let f = attack.forecast;
                let damage = f.defender_damage + f.wall_damage;
                if damage <= 0 || f.attacker_damage >= i32::from(u.hp) {
                    continue;
                }
                let melee = attack.mode == AttackMode::Melee;
                let city = matches!(
                    attack.target,
                    CombatTarget::City(_) | CombatTarget::District(_)
                );
                let kill = (!city || melee) && f.defender_damage >= i32::from(attack.target_hp);
                if !kill && melee && damage * 2 < f.attacker_damage {
                    continue;
                }
                if let Some(DefendHome { home_plot, .. }) = order {
                    // Do not abandon the garrison to chase a second threat.
                    if melee
                        && u.plot == *home_plot
                        && kill
                        && targets.enemies.iter().any(|other| {
                            other.plot != attack.target_plot
                                && v.rules().unit(other.kind).is_combat()
                                && v.distance(*home_plot, other.plot) <= 2
                        })
                    {
                        continue;
                    }
                }
                // Resolve kills first. Soften targets with ranged fire before
                // committing melee units, then use the updated HP next pass.
                let score = 2000 * i32::from(kill) + 500 * i32::from(!melee) + damage * 2
                    - f.attacker_damage;
                if score > priority {
                    priority = score;
                    best = Some(Command::Combat(CombatOrder::Attack {
                        attacker: id,
                        mode: attack.mode,
                        plot: attack.target_plot,
                    }));
                }
            }
        }
        if let Some(command) = best {
            return command;
        }
        if !self.activation.planned {
            if let Some(cmd) = self.plan_moves(v, rng, scratch, targets) {
                return cmd;
            }
            self.activation.planned = true;
        }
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
        targets: &Targets,
    ) -> Option<Command> {
        self.activation.routes.prune(v);
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        if let Some(cmd) = self.arrival_command(v, &mut q) {
            *scratch = q.into_scratch(None);
            return Some(cmd);
        }
        let mut danger = None;
        let mut reserved = Vec::new();
        // Garrison and raiding orders precede independent exploration.
        for scouting in [false, true] {
            for (id, u) in v.owned_units() {
                let def = v.rules().unit(u.kind);
                if u.movement.is_zero()
                    || self.activation.done.contains(&id)
                    || def.domain == Domain::Air
                    || (!def.is_combat() && !def.flags.can_improve)
                {
                    continue;
                }
                let order = targets
                    .orders
                    .get(id.index())
                    .and_then(|&i| self.operations.get(i));
                if matches!(order, Some(Scout { .. })) != scouting {
                    continue;
                }
                let home = match order {
                    Some(DefendHome { home_plot, .. }) => Some(*home_plot),
                    _ => None,
                };
                let tribe = u.tribe.and_then(|i| v.own_tribe(i));
                let raid = match order {
                    Some(RaidCity {
                        target_plot,
                        target_city,
                        phase,
                        ..
                    }) => Some((
                        if phase.rallying() {
                            tribe.map_or(*target_plot, |t| t.camp)
                        } else {
                            *target_plot
                        },
                        *target_city,
                        *phase,
                    )),
                    _ => None,
                };
                if def.is_combat() && home == Some(u.plot) {
                    continue;
                }
                let hostile = targets
                    .enemies
                    .iter()
                    .filter(|e| {
                        raid.is_none_or(|(city, _, _)| {
                            v.distance(u.plot, e.plot) <= 3 || v.distance(city, e.plot) <= 3
                        }) && home.is_none_or(|h| v.distance(h, e.plot) <= 4)
                    })
                    .min_by_key(|e| (v.distance(home.unwrap_or(u.plot), e.plot), e.hp));
                if def.is_combat()
                    && let Some(h) = home
                {
                    if hostile.is_none()
                        && v.distance(h, u.plot) <= 2
                        && (reserved.contains(&h)
                            || v.owned_units().any(|(_, other)| {
                                other.plot == h && v.rules().unit(other.kind).is_combat()
                            }))
                    {
                        continue;
                    }
                }
                // A healthy unassigned fighter without a target has no
                // movement objective. A reporting scout ignores danger.
                if u.hp >= 40 && !def.flags.can_improve && order.is_none() && hostile.is_none() {
                    continue;
                }
                if let Some(Scout {
                    camp,
                    report: Some(_),
                    ..
                }) = order
                {
                    if let Some(to) =
                        approach(&mut self.activation.routes, v, &mut q, u, *camp, &reserved)
                    {
                        self.queue_path(v, &mut q, u, to, &mut reserved);
                    }
                    continue;
                }
                let risk = danger.get_or_insert_with(|| {
                    q.take_movement_danger_for(|unit| {
                        let def = v.rules().unit(unit.kind);
                        if def.domain == Domain::Air
                            || (!def.is_combat() && !def.flags.can_improve)
                            || !self.activation.available(unit.id)
                        {
                            return false;
                        }
                        match targets
                            .orders
                            .get(unit.id.index())
                            .and_then(|&i| self.operations.get(i))
                        {
                            Some(Scout {
                                report: Some(_), ..
                            }) => false,
                            Some(DefendHome { home_plot, .. }) => {
                                !def.is_combat() || *home_plot != unit.plot
                            }
                            None => {
                                unit.hp < 40 || def.flags.can_improve || !targets.enemies.is_empty()
                            }
                            _ => true,
                        }
                    })
                });
                let safe = |p: PlotId| risk[p.index()] == 0;
                let free = |p: &PlotId| !reserved.contains(p);
                let mut goal = None;
                if scouting {
                    goal = self
                        .activation
                        .routes
                        .path(&mut q, u, None)
                        .and_then(|path| {
                            path.iter().rev().find(|a| {
                                a.turn == 0 && a.can_stop && safe(a.plot) && free(&a.plot)
                            })
                        })
                        .map(|a| a.plot);
                    if goal.is_none() {
                        goal = q
                            .reach(id, 1)
                            .iter()
                            .filter(|a| free(&a.plot))
                            .max_by_key(|a| {
                                let unseen = v
                                    .neighbors(a.plot)
                                    .into_iter()
                                    .filter(|p| p.is_some() && !v.is_discovered(*p))
                                    .count();
                                (
                                    std::cmp::Reverse(risk[a.plot.index()]),
                                    unseen,
                                    rng.below(256),
                                )
                            })
                            .map(|a| a.plot);
                    }
                } else if def.flags.can_improve {
                    goal = q
                        .reach(id, 1)
                        .iter()
                        .map(|a| a.plot)
                        .filter(free)
                        .filter(|&p| {
                            safe(p)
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
                        });
                } else if u.hp < 40 {
                    if !safe(u.plot) {
                        goal = q
                            .reach(id, 1)
                            .iter()
                            .map(|a| a.plot)
                            .filter(free)
                            .min_by_key(|&p| (risk[p.index()], home.map(|h| v.distance(p, h))))
                            .filter(|p| risk[p.index()] < risk[u.plot.index()]);
                    }
                } else {
                    let mode = [AttackMode::Ranged, AttackMode::Bombard, AttackMode::Melee]
                        .into_iter()
                        .find(|&mode| def.supports_attack_mode(mode));
                    let enemy = hostile.map(|e| e.plot);
                    let target = enemy.or(raid.map(|r| r.0));
                    if let (Some(mode), Some(target)) = (mode, target)
                        && (enemy.is_some()
                            || raid.is_some_and(|(_, _, phase)| phase.attacks_city(tribe)))
                    {
                        goal = q
                            .attack_origins(id, mode, target, 1)
                            .iter()
                            .copied()
                            .filter(free)
                            .filter(|p| *p != u.plot && home.is_none_or(|h| v.distance(*p, h) <= 4))
                            .min_by_key(|&p| (risk[p.index()], v.distance(u.plot, p)));
                    }
                    if goal.is_none()
                        && let Some((_, city, phase)) = raid
                        && phase.pillages()
                        && def.bombard == 0
                        && u.escort.is_none()
                    {
                        goal = q
                            .reach(id, 1)
                            .iter()
                            .map(|a| a.plot)
                            .filter(free)
                            .filter(|&p| {
                                v.visible_owning_city(p) == Some(city)
                                    && v.remembered_plot(p).is_some_and(|m| {
                                        (m.improvement.is_some()
                                            && !m.improvement_pillaged
                                            && v.rules().improvement(m.improvement).plunder
                                                != PlunderKind::None)
                                            || (m.district_kind.is_some()
                                                && m.wonder.is_none()
                                                && m.navigation
                                                    & c6_state::RememberedPlot::DISTRICT_ACTIVE
                                                    != 0
                                                && v.rules().district(m.district_kind).plunder
                                                    != PlunderKind::None)
                                    })
                            })
                            .min_by_key(|&p| (risk[p.index()], v.distance(u.plot, p)));
                    }
                    if goal.is_none()
                        && let Some(t) = target.or(home)
                    {
                        goal = q
                            .reach(id, 1)
                            .iter()
                            .map(|a| a.plot)
                            .filter(free)
                            .filter(|&p| {
                                home.is_none_or(|h| {
                                    v.distance(p, h) <= 4
                                        || v.distance(p, h) < v.distance(u.plot, h)
                                })
                            })
                            .filter(|&p| v.distance(p, t) < v.distance(u.plot, t))
                            .min_by_key(|&p| (v.distance(p, t), risk[p.index()]));
                        if goal.is_none() && v.distance(u.plot, t) > 2 {
                            goal =
                                approach(&mut self.activation.routes, v, &mut q, u, t, &reserved);
                        }
                    }
                }
                if let Some(to) = goal {
                    self.queue_path(v, &mut q, u, to, &mut reserved);
                }
            }
        }
        *scratch = q.into_scratch(danger);
        self.activation.steps.reverse();
        let n = self.activation.steps.len();
        for (index, _) in &mut self.activation.transits {
            *index = n - 1 - *index;
        }
        self.activation.transits.reverse();
        None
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
