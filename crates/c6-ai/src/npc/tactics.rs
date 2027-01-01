//! The activation owns attack forecasts. Controllers assign orders using
//! current observations and validate them again before execution.
use c6_sim::{CombatOrder, MovementOrder, UnitOrder};
mod attacks;
mod defense;
mod field;
mod formations;
mod influence;
use influence::Influence;
mod captives;
mod promotions;
pub use captives::Captive;
mod expedition;
mod exploration;
mod patrol;
pub(super) use patrol::Patrol;
mod operations;
mod pending;
mod progress;
pub(super) use progress::Progress;
use progress::{QueuedStep, Travel};
mod protection;
mod rampage;
mod refuge;
mod team;
use pending::{PendingActor, PendingStep};
pub(super) mod routes;
pub(crate) mod workers;
use super::{Contracts, MinorSeat, TacticalOrder, TacticalOrder::*, orders::Mission};

use c6_core::{PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, Domain};
use c6_sim::state::{Unit, UnitOrders};
use c6_sim::{
    Command,
    combat::CombatTarget,
    movement::{Arrival, SpatialQueries, SpatialScratch},
};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activation {
    pub(super) works: Vec<c6_sim::progression::works::Order>,
    pub(super) progress: Progress,
    pub(super) review: super::dispatch::Review,
    // CalculateBestUnits precedes this activation's research proposals.
    // Keep its unlock set stable across research, upgrade and production.
    pub(super) efficiency_techs: c6_core::BitMask128,
    pub(super) hostile_armies: Vec<(c6_core::UnitKind, i32)>,
    pub(super) turn: Option<u32>,
    pub(super) city_activations: Vec<(c6_core::CityId, u32)>,
    pub(super) done: Vec<UnitId>,
    // Make Formation and Operation Move process a unit before issuing
    // movement. Its controller can finish the route even when a step
    // failed, but later controllers cannot recruit it this activation.
    directed: Vec<UnitId>,
    // Operation Move selects destinations in roster order after sorting by
    // distance. A later member can use a station vacated by an earlier one.
    pub(super) marched: Vec<UnitId>,
    pub(super) pending_march: Option<crate::npc::RaidPhase>,
    pub(super) active: Option<super::schedule::Job>,
    pub(super) rampagers: Vec<UnitId>,
    pub(super) outbound: Option<bool>,
    pub(super) tree_cursor: usize,
    pub(super) courier_ready: Option<bool>,
    pub(super) completed: Vec<super::schedule::Job>,
    pub(super) recruit_detach: Vec<UnitId>,
    // Homeland uses the influence map sampled before AI activation.
    pub(super) military_danger: Vec<u16>,
    tribal_moves: progress::MovementBatch,
    // A raid phase has at most one Attack Units and one Attack City
    // node. Keep their cursors separate from interrupted travel.
    raid_units: Option<Mission>,
    raid_city: Option<Mission>,
    assaults: attacks::AssaultPass,
    independent: attacks::IndependentPass,
    city_events: attacks::CityPass,
    sheltered: Vec<PlotId>,
    patrol: Option<Vec<UnitId>>,
    battle: team::BattleLines,
    pub(super) defense: defense::Pass,
    volley: attacks::Volley,
    field_orders: attacks::FieldOrders,
    pending: Option<PendingStep>,
    formations: formations::Assignments,
}

pub(super) use attacks::Stop;

impl Activation {
    pub(super) fn stops(&self, unit: UnitId) -> &[Stop] {
        self.battle.plans.stops(unit)
    }

    pub(super) fn approach(
        &self,
        v: &PlayerView<'_>,
        u: &Unit,
        plot: PlotId,
        range: u32,
    ) -> Option<PlotId> {
        self.battle.plans.ring(v, u, plot, range, range > 0, 1)
    }

    pub(super) fn available(&self, id: UnitId) -> bool {
        !self.done.contains(&id) && !self.directed.contains(&id) && !self.assaults.retiring(id)
    }
    fn direct(&mut self, id: UnitId) {
        if !self.directed.contains(&id) {
            self.directed.push(id);
        }
    }
    pub(super) fn new(turn: u32) -> Self {
        Self {
            turn: Some(turn),
            ..Self::default()
        }
    }
}

/// Current sightings and blockers for the next decision.
#[derive(Debug, Default)]
pub(super) struct Targets {
    pub(super) jobs: Vec<super::schedule::Job>,
    observed: Option<(PlayerId, u32)>,
    sight: c6_sim::state::SightRevision,
    changed: c6_core::BitSet,
    plots: Vec<PlotId>,
    cities: Vec<(c6_core::CityId, PlotId)>,
    enemies: Vec<c6_view::VisibleUnit>,
    traders: Vec<PlotId>,
    foreign_primary: Vec<PlotId>,
    foreign_religious: Vec<PlotId>,
    support: Vec<c6_view::VisibleUnit>,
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
        let reset = v.sight_changes(&mut self.sight, &mut self.changed);
        // Fogged contacts age independently of sight revisions.
        self.enemies.retain(|u| v.is_visible(u.plot));
        let keep = |p: &PlotId| !reset && !self.changed.contains(p.index());
        self.plots.retain(keep);
        self.cities.retain(|(_, p)| keep(p));
        self.traders.retain(keep);
        self.foreign_primary.retain(keep);
        self.foreign_religious.retain(keep);
        self.enemies.retain(|u| keep(&u.plot));
        self.support.retain(|u| keep(&u.plot));
        if !reset && self.changed.iter_ones().next().is_none() {
            self.enemies.extend(v.recent_enemies());
            return;
        }

        let first = self.enemies.len();
        for i in self.changed.iter_ones() {
            let plot = PlotId::new(i as _);
            if !v.is_visible(plot) {
                continue;
            }
            if let Some((city, owner)) = v.visible_city_at(plot)
                && owner != v.actor()
                && v.is_at_war(owner)
            {
                self.cities.push((city, plot));
            }
            for u in v.visible_units_on(plot) {
                let d = v.rules().unit(u.kind);
                if d.flags.is_trader {
                    self.traders.push(plot);
                }
                if u.owner == v.actor() {
                    continue;
                }
                self.plots.push(plot);
                if !d.flags.is_trader {
                    if d.on_primary_layer() {
                        self.foreign_primary.push(plot);
                    } else if d.class == c6_rules::UnitClass::Religious {
                        self.foreign_religious.push(plot);
                    }
                }
                if v.is_at_war(u.owner) {
                    self.enemies.push(u);
                }
            }
        }
        for e in &self.enemies[first..] {
            let d = v.rules().unit(e.kind);
            if d.formation == c6_rules::FormationClass::Support
                && !d.is_combat()
                && self.single_primary_target(v, e)
            {
                self.support.push(*e);
            }
        }
        // Stable sort preserves arrival order inside each stack.
        self.plots.sort_unstable();
        self.cities.sort_unstable();
        self.enemies.sort_by_key(|u| u.plot);
        self.enemies.extend(v.recent_enemies());
        self.support.sort_by_key(|u| u.plot);
    }

    /// Targets.cpp checks the whole visible layer, including friendly
    /// units temporarily sharing a tile after capture or placement.
    fn lone_foreign(&self, v: &PlayerView<'_>, p: PlotId, layer: u16) -> bool {
        let foreign = if layer == c6_rules::UnitDef::PRIMARY {
            &self.foreign_primary
        } else {
            &self.foreign_religious
        };
        foreign.iter().filter(|&&at| at == p).take(2).count() == 1
            && !v
                .owned_units()
                .any(|(_, u)| u.plot == p && v.rules().unit(u.kind).layer_mask() == layer)
    }

    fn single_primary_target(&self, v: &PlayerView<'_>, e: &c6_view::VisibleUnit) -> bool {
        let p = e.plot;
        if !v.is_visible(p) {
            return v.recent_enemies().any(|u| u.id == e.id && u.plot == p);
        }
        !self.traders.contains(&p)
            && !v.is_visible_camp(p)
            && !v.is_visible_goody(p)
            && self.lone_foreign(v, p, c6_rules::UnitDef::PRIMARY)
            && v.visible_target(AttackMode::Melee, p) == Some(CombatTarget::Unit(e.id))
    }
}

/// Waiting never spends moves. Do not reissue the operation on an
/// already resting unit, even after the dispatch cursor is restored.
fn rest(v: &PlayerView<'_>, u: &Unit) -> Option<MovementOrder> {
    if u.is_waiting()
        || u.is_on_alert()
        || u.orders == UnitOrders::active(c6_sim::state::UnitOperation::Fortify)
    {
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
    pub(super) fn fortify(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        while let Progress::Fortify { cursor, .. } = &mut self.activation.progress {
            let (slot, instance) = v.player().next_unit_instance(*cursor)?;
            *cursor = slot + 1;
            let c6_sim::state::UnitInstance::Unit(unit) = instance else {
                continue;
            };
            let Some(u) = v.own_unit(unit) else { continue };
            if !u.movement.is_zero()
                && !u.has_moved
                && self.activation.available(unit)
                && u.orders != UnitOrders::active(c6_sim::state::UnitOperation::Fortify)
                && !matches!(
                    TacticalOrder::for_unit(v, &self.operations, unit),
                    Some(
                        RaidCity { .. }
                            | EscortCaptive { .. }
                            | Scout {
                                report: Some(_),
                                ..
                            }
                    )
                )
                && (v.rules().unit(u.kind).is_combat()
                    || v.player().kind == c6_sim::state::PlayerKind::FreeCities
                        && v.rules().unit(u.kind).flags.can_improve)
                && (v.player().kind != c6_sim::state::PlayerKind::CityState
                    || refuge::tactical(v, u)
                    || matches!(
                        TacticalOrder::for_unit(v, &self.operations, unit),
                        Some(TacticalOrder::Garrison { .. } | TacticalOrder::Relief { .. })
                    ))
            {
                self.activation.done.push(unit);
                if (v.player().kind == c6_sim::state::PlayerKind::FreeCities
                    && v.rules().unit(u.kind).flags.can_improve
                    || matches!(
                        TacticalOrder::for_unit(v, &self.operations, unit),
                        Some(Scout { .. })
                    ))
                    && v.can_skip(unit)
                {
                    return Some(Command::Movement(MovementOrder::SkipUnit { unit }));
                }
                if let Some(order) = rest(v, u) {
                    return Some(Command::Movement(order));
                }
            }
        }

        None
    }

    pub(super) fn travel(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        loop {
            if self.activation.movement().orders.is_none() {
                if let Some(cmd) = self.plan_moves(v, scratch, targets) {
                    return Some(cmd);
                }
            }
            if let Some(cmd) = self.next_move(v) {
                return Some(cmd);
            }
            if self.activation.movement().orders.is_none() {
                continue; // Replan after an assignment changed.
            }
            if self.activation.movement().exploration.is_none()
                && let Some(cmd) = self.wander_next(v, rng, scratch)
            {
                return Some(cmd);
            }
            if v.player().kind == c6_sim::state::PlayerKind::Barbarian
                && let Some(cmd) = self.safety_move(v, targets, scratch)
            {
                return Some(cmd);
            }
            if !self.explore(v, scratch, &mut targets.influence) {
                return None;
            }
        }
    }

    pub(super) fn next_move(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        while let Some(QueuedStep {
            unit,
            from,
            to,
            assignment,
            travel,
        }) = self.activation.movement().orders.as_mut()?.pop()
        {
            if TacticalOrder::for_unit(v, &self.operations, unit).and_then(|o| o.key())
                != assignment
            {
                // A reassignment invalidates just this actor's orders.
                continue;
            }
            if self.activation.done.contains(&unit)
                || !v
                    .own_unit(unit)
                    .is_some_and(|u| u.plot == from && !u.movement.is_zero() && !u.moved_into_zoc)
            {
                continue;
            }
            if matches!(
                assignment,
                Some(Mission::Assault(..) | Mission::Tribe(..) | Mission::Relief(..))
            ) {
                self.activation.direct(unit);
            }
            if travel == Travel::Swap {
                if v.swap_partner_at(unit, to)
                    .is_some_and(|other| v.can_swap_units(unit, other))
                {
                    return Some(Command::Movement(MovementOrder::SwapUnits {
                        avoid_danger: false,
                        unit,
                        to,
                    }));
                }
                continue;
            }
            if travel == Travel::Paradrop {
                self.activation.done.push(unit);
                if let Some(to) = v
                    .iter_paradrop_targets(unit)
                    .min_by_key(|&landing| v.distance(landing, to))
                {
                    return Some(Command::Movement(MovementOrder::Paradrop { unit, to }));
                }
                continue;
            }
            if let Travel::Via(via) = travel {
                if !v.can_queue_move_to(unit, to) {
                    continue;
                }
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
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        self.routes.prune(v);
        let mut q = v.spatial_queries(std::mem::take(scratch));
        if v.player().kind == c6_sim::state::PlayerKind::Barbarian
            && let Some(cmd) = self.homeland_plunder(v, targets, &mut q)
        {
            *scratch = q.into_scratch(None);
            return Some(cmd);
        }
        if let Some(cmd) = self
            .heal(v, &mut q, targets)
            .or_else(|| self.chase(v, targets))
        {
            *scratch = q.into_scratch(None);
            return Some(cmd);
        }
        self.activation.movement().orders = Some(Vec::new());
        let mut reserved = Vec::new();
        for (id, u) in v.units_in_slot_order() {
            let def = v.rules().unit(u.kind);
            if u.movement.is_zero()
                || self.activation.done.contains(&id)
                || (v.player().kind == c6_sim::state::PlayerKind::CityState
                    && !refuge::tactical(v, u))
                || def.domain == Domain::Air
                || (!def.is_combat() && !def.flags.can_improve)
            {
                continue;
            }
            let role = TacticalOrder::for_unit(v, &self.operations, id);
            let order = role.as_ref();
            if v.player().kind == c6_sim::state::PlayerKind::CityState
                && matches!(order, Some(Relief { .. }))
            {
                continue;
            }
            if matches!(
                order,
                Some(
                    EscortCaptive { .. }
                        | Scout { .. }
                        | RaidCity { .. }
                        | FreeCityAssault { .. }
                        | CityAssault(_)
                )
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
            let goal = if let Some(Relief { threat, .. }) = order {
                approach(&mut self.routes, v, &mut q, u, *threat, &reserved)
            } else if let Some(Garrison { home_plot, .. }) = order {
                approach(&mut self.routes, v, &mut q, u, *home_plot, &reserved)
            } else {
                None
            };
            if let Some(to) = goal {
                self.activation.queue_path(v, &mut q, u, to, &mut reserved);
            }
        }
        *scratch = q.into_scratch(None);
        self.assign_steps(v);
        self.finish_batch();
        None
    }
    fn assign_steps(&mut self, v: &PlayerView<'_>) {
        for step in self.activation.steps() {
            step.assignment =
                TacticalOrder::for_unit(v, &self.operations, step.unit).and_then(|o| o.key());
        }
    }
    pub(super) fn finish_batch(&mut self) {
        self.activation.steps().reverse();
    }
}
impl Activation {
    pub(super) fn movement(&mut self) -> &mut progress::MovementBatch {
        if matches!(
            self.progress,
            Progress::Economy(_) | Progress::Combat(_) | Progress::Strike
        ) {
            return &mut self.defense.movement;
        }
        if matches!(self.progress, Progress::Tribe) {
            return &mut self.tribal_moves;
        }
        let Progress::Movement(batch) = &mut self.progress else {
            unreachable!("movement phase")
        };
        batch
    }

    fn steps(&mut self) -> &mut Vec<QueuedStep> {
        self.movement()
            .orders
            .as_mut()
            .expect("collecting movement orders")
    }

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
            self.steps().push(QueuedStep {
                unit: u.id,
                from: u.plot,
                to,
                assignment,
                travel: Travel::Step,
            });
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
            self.steps().push(QueuedStep {
                unit: id,
                from,
                to: a.plot,
                assignment,
                travel: if !via.is_empty() || a.tunnel {
                    Travel::Via(std::mem::take(&mut via))
                } else {
                    Travel::Step
                },
            });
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
                .search(v, q, u, p, None)?
                .iter()
                .rev()
                .find(|a| a.turn == 0 && a.can_stop && !reserved.contains(&a.plot))
                .map(|a| a.plot)
        })
}
pub(super) fn movement(v: &PlayerView<'_>, u: &Unit, path: &[Arrival]) -> Option<Command> {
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
