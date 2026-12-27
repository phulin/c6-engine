//! One observed movement batch per activation. Re-evaluate attacks against
//! the live view between orders, including after a unit changes position.
use c6_sim::{CombatOrder, MovementOrder, UnitOrder};
mod attacks;
mod field;
mod formations;
mod influence;
use influence::Influence;
mod promotions;
pub(super) use attacks::defensive_strike;
mod captives;
pub use captives::Captive;
mod expedition;
mod exploration;
mod operations;
mod pending;
mod protection;
mod rampage;
mod refuge;
mod team;
use pending::{PendingActor, PendingStep};
pub(super) mod routes;
pub(crate) mod workers;
use super::{Contracts, MinorSeat, TacticalOrder, TacticalOrder::*, orders::Mission};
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
    pub phase: super::ActivationPhase,
    pub(super) research: super::research::Track,
    pub(super) review: super::dispatch::Review,
    pub(super) cursor: usize,
    // CalculateBestUnits precedes this activation's research proposals.
    // Keep its unlock set stable across research, upgrade and production.
    pub(super) efficiency_techs: c6_core::BitMask128,
    pub(super) economy: super::production::EconomicActivation,
    pub(super) turn: Option<u32>,
    batch: MovementBatch,
    // Reversed for pop(). A step is valid only from its expected origin.
    steps: Vec<(UnitId, PlotId, PlotId, Option<Mission>)>,
    // Sparse routes keyed by the number of steps left after popping.
    transits: Vec<(usize, Vec<PlotId>)>,
    pub(super) done: Vec<UnitId>,
    pub(super) settlers: Option<super::settlement::Plan>,
    sheltered: Vec<PlotId>,
    evacuations: Option<Vec<refuge::Evacuation>>,
    battle: team::BattleLines,
    volley: attacks::Volley,
    camps: attacks::CampPass,
    exploration: exploration::Exploration,
    field_orders: attacks::FieldOrders,
    pending: Option<PendingStep>,
    formations: formations::Assignments,
}

// Invalidating an obsolete mission starts a new movement batch without
// rewinding the activation or replaying previous economic and combat phases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum MovementBatch {
    #[default]
    PlanMovement,
    Travel,
    PlanExploration,
    Scout,
    Complete,
}

impl Activation {
    pub(super) fn replan(&mut self) {
        self.batch = MovementBatch::PlanMovement;
        self.steps.clear();
        self.transits.clear();
        self.volley = Default::default();
    }
    pub(super) fn available(&self, id: UnitId) -> bool {
        !self.done.contains(&id)
    }
    pub(super) fn new(turn: u32) -> Self {
        Self {
            turn: Some(turn),
            ..Self::default()
        }
    }
}

/// Recheck every in-range attack so HP,
/// sight, flanking, support and promotion changes always use the live view.
#[derive(Debug, Default)]
pub(super) struct Targets {
    pub(super) interrupts: super::raids::Interrupts,
    observed: Option<(PlayerId, u32)>,
    shape: (u16, u16, bool),
    plots: Vec<PlotId>,
    enemies: Vec<c6_view::VisibleUnit>,
    traders: Vec<PlotId>,
    foreign_primary: Vec<PlotId>,
    foreign_religious: Vec<PlotId>,
    support: Vec<c6_view::VisibleUnit>,
    nearest: Vec<u32>,
    pub(super) influence: Influence,
}

impl Targets {
    pub(super) fn invalidate(&mut self) {
        self.observed = None;
    }

    pub(super) fn observe(&mut self, v: &PlayerView<'_>) {
        if self.observed != Some((v.actor(), v.turn())) {
            self.refresh(v);
        }
    }

    fn refresh(&mut self, v: &PlayerView<'_>) {
        self.observed = Some((v.actor(), v.turn()));
        let shape = (v.map_width(), v.map_height(), v.wraps_x());
        let mut changed = self.shape != shape;
        self.shape = shape;
        let mut count = 0;
        // Occupied trade layers suppress targets below them, even when
        // the trader belongs to a friendly or neutral player.
        self.traders.clear();
        self.traders.extend(
            v.owned_units()
                .filter(|(_, u)| v.rules().unit(u.kind).flags.is_trader)
                .map(|(_, u)| u.plot),
        );
        self.foreign_primary.clear();
        self.foreign_religious.clear();
        self.enemies.clear();
        let units = v.iter_visible_foreign_units().map(|u| {
            let d = v.rules().unit(u.kind);
            if d.flags.is_trader {
                self.traders.push(u.plot);
            } else if d.on_primary_layer() {
                self.foreign_primary.push(u.plot);
            } else if d.class == c6_rules::UnitClass::Religious {
                self.foreign_religious.push(u.plot);
            }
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
        self.support.clear();
        for e in &self.enemies {
            let d = v.rules().unit(e.kind);
            if d.formation == c6_rules::FormationClass::Support
                && !d.is_combat()
                && self.single_primary_target(v, e)
            {
                self.support.push(*e);
            }
        }
        if changed || count != self.plots.len() {
            self.plots.truncate(count);
            self.nearest.clear();
            self.nearest.resize(v.plot_count(), u32::MAX);
        }
    }

    // Targets.cpp considers a lone primary unit after defenders, camps,
    // villages and the entire trade layer. Count neutrals but never unseen units.
    fn single_primary_target(&self, v: &PlayerView<'_>, e: &c6_view::VisibleUnit) -> bool {
        let p = e.plot;
        !self.traders.contains(&p)
            && !v.is_visible_camp(p)
            && !v.is_visible_village(p)
            && self
                .foreign_primary
                .iter()
                .filter(|&&at| at == p)
                .take(2)
                .count()
                == 1
            && v.visible_target(AttackMode::Melee, p) == Some(CombatTarget::Unit(e.id))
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

/// Waiting never spends moves. Do not reissue the operation on an
/// already resting unit, even after the dispatch cursor is restored.
fn rest(v: &PlayerView<'_>, u: &Unit) -> Option<MovementOrder> {
    if u.is_waiting() || u.is_on_alert() || u.standing_order == StandingOrder::Fortify {
        return None;
    }
    let unit = u.id;
    if v.can_fortify(unit) {
        Some(MovementOrder::FortifyUnit { unit })
    } else if v.can_skip(unit) {
        Some(MovementOrder::SkipUnit { unit })
    } else {
        None
    }
}

impl MinorSeat {
    pub(super) fn tactics(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
        review: bool,
    ) -> Command {
        use super::ActivationPhase::*;
        let phase = self.activation.phase;
        // A restored driver starts without observation caches. The cache
        // determines only what to rebuild, never which phases to run.
        if phase < Fortify || phase == Workers || review {
            targets.observe(v);
        }
        // Completing a stationary camp fortification cannot reveal a
        // target. Resume the camp list without restarting higher attacks.
        if phase == Combat
            && !review
            && self.activation.camps.started()
            && let Some(cmd) = self.resume_camps(v, targets, scratch)
        {
            return cmd;
        }
        // Workers and movement can expose a target or bring it in range.
        // Finish the reaction without restarting the interrupted phase.
        if review
            && phase > Combat
            && let Some(cmd) = self.choose_action(v, targets, scratch)
        {
            return cmd;
        }
        loop {
            self.activation.phase = match self.activation.phase {
                Rampage => {
                    if let Some(cmd) = self.rampage(v, targets, scratch) {
                        return cmd;
                    }
                    Combat
                }
                Combat => {
                    if let Some(cmd) = self.choose_action(v, targets, scratch) {
                        return cmd;
                    }
                    Movement
                }
                Movement | Exploration => match self.activation.batch {
                    MovementBatch::PlanMovement => {
                        if let Some(cmd) = self.plan_moves(v, rng, scratch, targets) {
                            return cmd;
                        }
                        self.activation.batch = MovementBatch::Travel;
                        self.activation.phase
                    }
                    MovementBatch::Travel | MovementBatch::Scout => {
                        if let Some(cmd) = self.next_move(v) {
                            return cmd;
                        }
                        if self.activation.batch == MovementBatch::PlanMovement {
                            continue; // A queued mission has changed.
                        }
                        self.activation.batch = MovementBatch::PlanExploration;
                        Exploration
                    }
                    MovementBatch::PlanExploration => {
                        if self.explore(v, scratch, &mut targets.influence) {
                            self.activation.batch = MovementBatch::Scout;
                            Exploration
                        } else {
                            self.activation.batch = MovementBatch::Complete;
                            Fortify
                        }
                    }
                    MovementBatch::Complete => Fortify,
                },
                Fortify => {
                    while let Some(&unit) = v.player().units.get(self.activation.cursor) {
                        self.activation.cursor += 1;
                        let Some(u) = v.own_unit(unit) else { continue };
                        if !u.movement.is_zero()
                            && !u.has_moved
                            && self.activation.available(unit)
                            && u.standing_order != StandingOrder::Fortify
                            && v.rules().unit(u.kind).is_combat()
                            && (v.player().kind != c6_state::PlayerKind::CityState
                                || refuge::tactical(v, u)
                                || matches!(
                                    TacticalOrder::for_unit(v, &self.operations, unit),
                                    Some(TacticalOrder::Garrison { .. })
                                ))
                        {
                            self.activation.done.push(unit);
                            if let Some(order) = rest(v, u) {
                                return Command::Movement(order);
                            }
                        }
                    }
                    // Control priorities run in descending order. Tactical
                    // movement (1) finishes before ordinary Homeland (0).
                    Workers
                }
                Workers => {
                    if v.player().kind == c6_state::PlayerKind::CityState {
                        if let Some(cmd) = self.activation.settle(v, rng, scratch) {
                            return cmd;
                        }
                        if let Some(cmd) = self.homeland_action(v, targets, scratch) {
                            return cmd;
                        }
                    }
                    if v.player().kind != c6_state::PlayerKind::Barbarian {
                        super::homeland::observe(v, &mut self.observations, false);
                    }
                    End
                }
                End => return Command::EndTurn,
                _ => unreachable!("non-tactical phase"),
            }
        }
    }

    fn next_move(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        while let Some((unit, from, to, assignment)) = self.activation.steps.pop() {
            let route = self
                .activation
                .transits
                .last()
                .is_some_and(|(n, _)| *n == self.activation.steps.len())
                .then(|| self.activation.transits.pop())
                .flatten();
            if v.player().kind == c6_state::PlayerKind::Barbarian
                && TacticalOrder::for_unit(v, &[], unit).and_then(|o| o.key()) != assignment
            {
                self.activation.replan();
                return None;
            }
            if self.activation.done.contains(&unit)
                || !v
                    .own_unit(unit)
                    .is_some_and(|u| u.plot == from && !u.movement.is_zero())
            {
                continue;
            }
            if let Some((_, via)) = route {
                return Some(Command::Movement(MovementOrder::MoveVia {
                    unit,
                    via,
                    destination: to,
                }));
            }
            if v.distance(from, to) == 1 && v.can_step(unit, to) {
                return Some(Command::Movement(MovementOrder::MoveUnit { unit, to }));
            }
        }

        None
    }
    fn plan_moves(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        self.routes.prune(v);
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        if let Some(cmd) = self.arrival_command(v, &mut q) {
            self.activation.replan();
            *scratch = q.into_scratch(None);
            return Some(cmd);
        }
        if let Some(cmd) = self.chase(v, &mut q, targets) {
            *scratch = q.into_scratch(None);
            return Some(cmd);
        }
        let mut reserved = Vec::new();
        self.plan_expeditions(v, &mut q, &mut reserved, &mut targets.influence);
        for (id, u) in v.owned_units() {
            let def = v.rules().unit(u.kind);
            if u.movement.is_zero()
                || self.activation.done.contains(&id)
                || (v.player().kind == c6_state::PlayerKind::CityState && !refuge::tactical(v, u))
                || def.domain == Domain::Air
                || (!def.is_combat() && !def.flags.can_improve)
            {
                continue;
            }
            let role = TacticalOrder::for_unit(v, &self.operations, id);
            let order = role.as_ref();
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
            let goal =
                if def.flags.can_improve && v.player().kind != c6_state::PlayerKind::CityState {
                    let risk = targets.influence.get(&mut q);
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
                    && targets.influence.get(&mut q)[u.plot.index()] == 0
                {
                    if def.domain != Domain::Sea
                        || v.remembered_plot(u.plot)
                            .is_some_and(|m| m.owner() == Some(v.actor()))
                    {
                        continue;
                    }
                    // ExecuteHealMoves only issues a return order for INVALID_LOCATION.
                    // Both a usable port and a valid alternate process the ship in place.
                    let goal = v
                        .owned_cities()
                        .min_by_key(|(_, c)| v.distance(c.plot, u.plot))
                        .filter(|(city, _)| q.alternate_by_city(id, *city, 10).is_none())
                        .and_then(|(_, nearest)| q.route(id, nearest.plot))
                        .and_then(|path| {
                            path.iter()
                                .rfind(|a| a.turn == 0 && a.can_stop && !reserved.contains(&a.plot))
                        })
                        .map(|a| a.plot);
                    if goal.is_none() {
                        self.activation.done.push(id);
                    }
                    goal
                } else if let Some(Relief { threat, .. }) = order {
                    approach(&mut self.routes, v, &mut q, u, *threat, &reserved)
                } else if let Some(Garrison { home_plot, .. }) = order {
                    approach(&mut self.routes, v, &mut q, u, *home_plot, &reserved)
                } else {
                    field::wander(v, &mut q, u, targets, &reserved, rng).filter(|&to| to != u.plot)
                };
            if let Some(to) = goal {
                self.activation.queue_path(v, &mut q, u, to, &mut reserved);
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
}
impl Activation {
    fn queue_path(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        u: &Unit,
        to: PlotId,
        reserved: &mut Vec<PlotId>,
    ) {
        if v.distance(u.plot, to) == 1 && v.can_step(u.id, to) {
            let assignment = TacticalOrder::for_unit(v, &[], u.id).and_then(|o| o.key());
            self.steps.push((u.id, u.plot, to, assignment));
            reserved.push(to);
        } else if let Some(path) = q.take_path_to(u.id, to) {
            self.queue_arrivals(v, u, path, reserved);
        }
    }

    fn queue_arrivals(
        &mut self,
        v: &PlayerView<'_>,
        u: &Unit,
        path: &[Arrival],
        reserved: &mut Vec<PlotId>,
    ) {
        let id = u.id;
        let assignment = TacticalOrder::for_unit(v, &[], id).and_then(|o| o.key());
        let mut from = u.plot;
        let mut via = Vec::new();
        for a in path.iter().take_while(|a| a.turn == 0) {
            if !a.can_stop {
                via.push(a.plot);
                continue;
            }
            if !via.is_empty() || a.tunnel {
                self.transits
                    .push((self.steps.len(), std::mem::take(&mut via)));
            }
            self.steps.push((id, from, a.plot, assignment));
            from = a.plot;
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
