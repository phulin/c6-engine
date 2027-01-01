//! City-State builder operations. Work in the city hexspace is valued by
//! CityBuild. Homeland handles unassigned builders and resources beyond it.
use super::super::value::{amenity, income};
use super::*;
use crate::npc::NpcOperation;
use c6_core::UnitKind;
use c6_core::{CityId, ImprovementKind, TechKind};
use c6_rules::ResourceClass;
use c6_sim::BuilderAction;

mod forecast;
use forecast::Task;
pub(in crate::npc) use forecast::{best_purchase, resource, resource_at};

fn outside(v: &PlayerView<'_>, u: &Unit) -> Option<PlotId> {
    v.neighborhood(u.plot, 10).find(|&p| {
        let Some(owner) = v.visible_owning_city(p) else {
            return false;
        };
        let Some(m) = v.remembered_plot(p) else {
            return false;
        };
        m.owner() == Some(v.actor())
            && m.improvement.is_none()
            && v.homeland_resource(p).is_some_and(|k| {
                matches!(
                    v.rules().resource(k).class,
                    ResourceClass::Luxury | ResourceClass::Strategic
                )
            })
            && v.owned_cities()
                .any(|(id, c)| id == owner && v.distance(c.plot, p) >= 4)
    })
}

#[derive(Clone, Copy)]
struct Shelter {
    arrival: Stop,
    danger: u16,
    friendly: bool,
    defended: bool,
    distance: u32,
    goal_distance: Option<u32>,
    water: bool,
}

impl Shelter {
    // InfluenceMap::GetSafestMovePlotFor has asymmetric comparisons.
    // In particular, two safe stops prefer spending more movement.
    fn beats(self, last: Self, unguarded: bool, fighter: bool) -> bool {
        if unguarded && !last.water && self.water && self.danger > 0 {
            return false;
        }
        if self.defended {
            return !last.defended || self.danger < last.danger;
        }
        let fewer = self.arrival.remaining < last.arrival.remaining;
        if self.danger == 0 && !last.defended {
            return last.danger > 0 || (!last.friendly && self.friendly) || fewer;
        }
        if self.friendly {
            return last.danger > 0
                && !last.defended
                && (!last.friendly
                    || self.danger < last.danger
                    || self.danger == last.danger && fewer);
        }
        if let (Some(to), Some(previous)) = (self.goal_distance, last.goal_distance)
            && to < previous
            && (fighter || to > 0)
        {
            return true;
        }
        self.danger < last.danger || (self.danger == last.danger && self.distance > last.distance)
    }
}

pub(super) fn safest_plot(
    v: &PlayerView<'_>,
    u: &Unit,
    stops: &[Stop],
    danger: &[u16],
    used: &[PlotId],
) -> Option<PlotId> {
    safest_towards(v, u, stops, danger, used, None, false)
}

pub(super) fn safest_towards(
    v: &PlayerView<'_>,
    u: &Unit,
    stops: &[Stop],
    danger: &[u16],
    used: &[PlotId],
    goal: Option<PlotId>,
    retain_move: bool,
) -> Option<PlotId> {
    let fighter = v.observed_weapon(u.id, AttackMode::Melee).unwrap_or(0) > 0;
    let unguarded = u.escort.is_none() && v.rules().unit(u.kind).melee == 0;
    let mut best = None;
    for &arrival in stops {
        let p = arrival.plot;
        if p == u.plot
            || retain_move && arrival.remaining < c6_core::MovementPoints::ONE
            || used.contains(&p)
            || arrival.turn != 0
            || v.fallout(p).is_some_and(|n| n > 0)
            || !v.tactical_stop(u.id, p, true)
        {
            continue;
        }
        let Some(m) = v.remembered_plot(p) else {
            continue;
        };
        let friendly = m.owner() == Some(v.actor());
        let defended = friendly
            && (m.district_kind.is_some() && v.rules().district(m.district_kind).defensible
                || v.owned_cities().any(|(_, c)| c.plot == p));
        let candidate = Shelter {
            arrival,
            danger: danger[p.index()],
            friendly,
            defended,
            distance: v.distance(u.plot, p),
            goal_distance: goal.map(|g| v.distance(p, g)),
            water: m.terrain.is_water(),
        };
        if best.is_none_or(|old| candidate.beats(old, unguarded, fighter)) {
            best = Some(candidate)
        }
    }
    Some(best?.arrival.plot)
}

/// One improvement event per city. Other seats' trees stay alive while this
/// seat acts. A cleared plot stays reserved until its construction stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Contract {
    pub(in crate::npc) city: CityId,
    worker: UnitKind,
    builder: Option<UnitId>,
    work_from: Option<PlotId>,
    plot: PlotId,
    kind: ImprovementKind,
    action: Option<BuilderAction>,
    finished: Option<u32>,
    value: i32,
    research_wait: u8,
    clear_wait: u8,
    build_wait: u8,
}

impl Contract {
    pub(in crate::npc) fn awaiting(&self, v: &PlayerView<'_>, city: CityId, plot: PlotId) -> bool {
        self.city == city
            && self.plot == plot
            && self.finished.is_none()
            && self.builder.is_none_or(|id| v.own_unit(id).is_none())
            && self.active(v)
    }
    pub(in crate::npc) fn assign_trained(&mut self, id: UnitId) {
        self.builder = Some(id);
    }

    fn new(city: CityId, job: &Task, worker: UnitKind) -> Self {
        Self {
            city,
            worker,
            builder: None,
            work_from: None,
            plot: job.plot,
            kind: job.kind,
            action: job.action,
            finished: None,
            value: job.value,
            research_wait: 0,
            clear_wait: 0,
            build_wait: 0,
        }
    }
    // CheckPlot chooses the first empty owned neighbor, falling back
    // to the last empty passable neighbor. Retain it during travel.
    fn destination(&mut self, v: &PlayerView<'_>) -> Option<PlotId> {
        if !v.rules().improvement(self.kind).adjacent_build {
            return Some(self.plot);
        }
        if self.work_from.is_none() {
            for p in v.ring(self.plot, 1) {
                if !v.known_passable(p)
                    || v.visible_units_on(p)
                        .any(|u| v.rules().unit(u.kind).on_primary_layer())
                {
                    continue;
                }
                self.work_from = Some(p);
                if v.remembered_plot(p)?.owner() == Some(v.actor()) {
                    break;
                }
            }
        }
        self.work_from
    }

    fn work(&self, v: &PlayerView<'_>, builder: UnitId) -> Option<Command> {
        let improvement = self.kind;
        Some(Command::Unit(if let Some(action) = self.action {
            v.builder_action_yields(builder, action)?;
            UnitOrder::BuilderAction { builder, action }
        } else if self.work_from.is_some() {
            if !v.can_improve_adjacent(builder, self.plot, improvement) {
                return None;
            }
            UnitOrder::ImproveAdjacent {
                builder,
                plot: self.plot,
                improvement,
            }
        } else {
            if !v.legal_improvements(builder).contains(&improvement) {
                return None;
            }
            UnitOrder::ImproveTile {
                builder,
                improvement,
            }
        }))
    }

    // BuildImprovementNode resolves repair versus construction from the
    // live tile, including when it changed after the builder was sent.
    fn refresh(&mut self, v: &PlayerView<'_>) -> bool {
        if self.finished.is_none()
            && matches!(self.action, None | Some(BuilderAction::RepairImprovement))
        {
            // CheckPlot fails when another builder has already completed
            // the requested improvement. Do not clear it to rebuild it.
            if v.remembered_plot(self.plot)
                .is_some_and(|m| m.improvement == self.kind && !m.improvement_pillaged)
            {
                return false;
            }
            self.action = (v.repairable_improvement(self.plot) == Some(self.kind))
                .then_some(BuilderAction::RepairImprovement)
                .or_else(|| {
                    v.worker_clearance(self.plot, self.kind, true)?
                        .first()
                        .copied()
                });
        }
        self.active(v)
    }
    fn active(self, v: &PlayerView<'_>) -> bool {
        if let Some(turn) = self.finished {
            return turn == v.turn();
        }
        if v.visible_owning_city(self.plot) != Some(self.city)
            || !v.player().cities.contains(&self.city)
        {
            return false;
        }
        if forecast::queued(v, self.plot) {
            return false;
        }
        if self.action == Some(BuilderAction::RepairImprovement) {
            v.repairable_improvement(self.plot) == Some(self.kind)
        } else {
            v.worker_can_improve(self.plot, self.kind, self.action, true)
        }
    }

    // Add Goal Tech submits one technology contract. The improvement's
    // prerequisite precedes the additional requirements of its plot.
    fn clearance_tech(self, v: &PlayerView<'_>) -> Option<TechKind> {
        let m = v.remembered_plot(self.plot)?;
        let r = v.rules();
        if m.resource.is_some() {
            let resource = r.resource(m.resource);
            for k in Some(resource.improvement)
                .into_iter()
                .chain(resource.water_improvement)
            {
                if let Some(t) = r.improvement(k).prereq_tech
                    && !v.player().has_tech(t)
                {
                    return Some(t);
                }
            }
        }
        let harvest = match self.action? {
            BuilderAction::RemoveFeature => {
                r.feature_removal.iter().find(|(f, _)| *f == m.feature)?.1
            }
            BuilderAction::HarvestResource if m.resource.is_some() => {
                r.resource(m.resource).harvest?
            }
            _ => return None,
        };
        (!v.player().has_tech(harvest.tech)).then_some(harvest.tech)
    }

    pub(in crate::npc) fn clearance_goal(self, v: &PlayerView<'_>) -> Option<(TechKind, i32)> {
        let tech = self.clearance_tech(v)?;
        if v.rules()
            .improvement(self.kind)
            .prereq_tech
            .is_some_and(|t| !v.player().has_tech(t))
        {
            return None;
        }
        self.active(v).then_some((tech, self.value))
    }

    fn can_dispatch(self, v: &PlayerView<'_>) -> bool {
        match self.action {
            None => {
                self.clearance_tech(v).is_none()
                    && v.worker_can_improve(self.plot, self.kind, None, false)
            }
            Some(BuilderAction::RepairImprovement) => {
                self.clearance_tech(v).is_none()
                    && v.repairable_improvement(self.plot) == Some(self.kind)
            }
            // Build City Improvement runs Check Plot, recruitment and travel
            // for clearing alongside Add Goal Tech. Only construction waits
            // for both branches. The clearing site was checked by active().
            Some(_) => true,
        }
    }
}
impl Contracts {
    pub(in crate::npc) fn review_sites(&mut self, v: &PlayerView<'_>) {
        self.workers.retain_mut(|c| {
            // Find Available Unit runs once per tree update. A builder lost
            // during execution can be replaced on the next activation.
            c.builder = c.builder.filter(|&id| {
                v.own_unit(id)
                    .is_some_and(|u| u.kind == c.worker && u.charges > 0)
            });
            c.refresh(v)
        });
        self.review_cities(v);
    }

    pub fn worker_goals(&self, v: &PlayerView<'_>) -> Vec<(ImprovementKind, PlotId, i32)> {
        self.workers
            .iter()
            .filter(|c| c.finished.is_none() && c.active(v))
            .map(|c| (c.kind, c.plot, c.value))
            .collect()
    }

    pub(in crate::npc) fn reservation(
        &self,
        v: &PlayerView<'_>,
        city: CityId,
    ) -> Option<(PlotId, i32)> {
        self.workers
            .iter()
            .find(|c| c.city == city && c.finished.is_none() && c.active(v))
            .map(|c| (c.plot, c.value))
    }
    pub(in crate::npc) fn reserve_worker(
        &mut self,
        v: &PlayerView<'_>,
        military: &crate::npc::production::Military,
        city: CityId,
        district: Option<PlotId>,
        can_start: bool,
    ) {
        let origin = self.worker_origin(city);
        self.workers.retain_mut(|c| {
            if c.city != city {
                return true;
            }
            if !c.refresh(v) || Some(c.plot) == district {
                return false;
            }
            if c.finished.is_some() {
                return true;
            }
            let d = v.rules().improvement(c.kind);
            let p = v.player();
            let tech = d
                .prereq_tech
                .filter(|&t| !p.has_tech(t))
                .or_else(|| c.clearance_tech(v));
            let waiting = tech.is_some() || d.prereq_civic.is_some_and(|k| !p.has_civic(k));
            if waiting {
                if tech.is_some() && tech == p.current_tech
                    || d.prereq_civic.is_some() && d.prereq_civic == p.current_civic
                {
                    c.research_wait = 0;
                } else if c.research_wait >= 10 {
                    return false;
                } else {
                    c.research_wait += 1;
                }
                if c.action.is_none() {
                    return true;
                }
            } else {
                c.research_wait = 0;
            }
            let clock = if matches!(c.action, None | Some(BuilderAction::RepairImprovement)) {
                &mut c.build_wait
            } else {
                &mut c.clear_wait
            };
            if c.builder.is_some_and(|u| v.own_unit(u).is_some())
                || origin
                    .and_then(|id| v.own_city(id))
                    .and_then(|city| city.active_order())
                    .is_some_and(|o| o.item.unit() == Some(c.worker))
            {
                *clock = 0;
            } else if *clock >= 8 {
                return false;
            } else {
                *clock += 1;
            }
            true
        });
        if can_start
            && !self.workers.iter().any(|c| c.city == city)
            && let Some(job) = forecast::plan(v,military,city,district)
            // CheckPlot resolves BuilderType once per tree. Ownership
            // alone cannot qualify a type that no city can train.
            && let Some(worker) = v.worker_type(job.kind)
            && v.owned_cities().any(|(id, _)| {
                v.production_cost(id, c6_sim::state::ProductionItem::Unit(worker)).is_some()
            })
        {
            self.workers.push(Contract::new(city, &job, worker));
        }
    }

    // Build City Improvement nodes 13 and 23 do not set Required City.
    // A city may train a builder for a different city's reserved site.
    pub(in crate::npc) fn builder_request(
        &self,
        v: &PlayerView<'_>,
        city: CityId,
    ) -> Option<(UnitKind, i32)> {
        let task = self.workers.iter().find(|task| task.city == city)?;
        if !task.can_dispatch(v) {
            return None;
        }
        let (_, score) = self.reservation(v, city)?;
        let builder = task.worker;
        if v.units_in_slot_order().any(|(id, u)| {
            u.kind == builder
                && u.charges > 0
                && !self
                    .workers
                    .iter()
                    .any(|c| c.city != city && c.builder == Some(id))
        }) || self.worker_origin(city).is_some()
        {
            return None;
        }
        Some((builder, score))
    }

    pub(in crate::npc) fn protects(&self, unit: UnitId) -> bool {
        self.workers.iter().any(|c| c.builder == Some(unit))
    }

    pub(in crate::npc) fn choose_worker(
        &mut self,
        activation: &mut Activation,
        operations: &[NpcOperation],
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
        influence: &mut Influence,
    ) -> Option<Command> {
        self.workers.retain_mut(|contract| contract.refresh(v));
        let builders: Vec<_> = v
            .units_in_slot_order()
            .filter_map(|(_, u)| {
                (v.rules().unit(u.kind).build_charges
                    && u.charges > 0
                    && activation.homeland_recruit(v, u))
                .then_some(u)
            })
            .collect();
        if builders.is_empty() {
            return None;
        }
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let result = self.assign(activation, operations, v, &builders, &mut q, influence);
        *scratch = q.into_scratch(None);
        result
    }

    fn assign(
        &mut self,
        activation: &mut Activation,
        operations: &[NpcOperation],
        v: &PlayerView<'_>,
        builders: &[&Unit],
        q: &mut SpatialQueries<'_>,
        influence: &mut Influence,
    ) -> Option<Command> {
        for city in v.player().cities_in_slot_order() {
            let Some(index) = self.workers.iter().position(|c| c.city == city) else {
                continue;
            };
            let contract = &mut self.workers[index];
            if contract.finished.is_some() || !contract.can_dispatch(v) {
                continue;
            }
            let Some(destination) = contract.destination(v) else {
                continue;
            };
            let kind = contract.worker;
            let target = contract.plot;
            let bound = contract.builder;
            let Some(u) = (match bound {
                Some(id) => v.own_unit(id).filter(|u| u.kind == kind && u.charges > 0),
                None => builders
                    .iter()
                    .copied()
                    .filter(|u| u.kind == kind && !self.protects(u.id))
                    .min_by_key(|u| v.distance(u.plot, target)),
            }) else {
                continue;
            };
            if !activation.homeland_recruit(v, u) {
                continue;
            }
            let contract = &mut self.workers[index];
            contract.builder = Some(u.id);
            // Control::Manager exits a formation on recruitment when a
            // different controller already owns another member.
            if bound.is_none()
                && u.escort.is_some()
                && v.formation_members(u.id)
                    .into_iter()
                    .flatten()
                    .any(|member| {
                        member != u.id && TacticalOrder::for_unit(v, operations, member).is_some()
                    })
            {
                return Some(Command::Movement(MovementOrder::BreakEscort { unit: u.id }));
            }
            let cmd = if destination == u.plot {
                let Some(order) = contract.work(v, u.id) else {
                    // Clear Plot runs concurrently with Add Goal Tech. A legal
                    // harvest can proceed while a resource improvement is locked.
                    if contract.clearance_tech(v).is_some() {
                        activation.done.push(u.id);
                        continue;
                    }
                    self.workers.remove(index);
                    continue;
                };
                activation.done.push(u.id);
                contract.builder = None;
                if matches!(
                    contract.action,
                    None | Some(BuilderAction::RepairImprovement)
                ) {
                    contract.finished = Some(v.turn())
                }
                contract.action = None;
                order
            } else {
                let levels = influence.get(q);
                let can_act = q.planner_can_reach(u.id, destination, 1, 0, true);
                if bound.is_none()
                    && !can_act
                    && !q.planner_can_reach(u.id, destination, 1, 0, false)
                    && q.ordered(
                        u.id,
                        destination,
                        c6_sim::movement::search::MovementPolicy::KNOWN,
                    )
                    .is_none()
                {
                    contract.builder = None;
                    contract.work_from = None;
                    continue;
                }
                // MoveUnit processes its chosen unit even when the danger check suppresses the request.
                if levels[destination.index()] != 0 {
                    activation.done.push(u.id);
                    if can_act
                        && let Some(
                            action @ (BuilderAction::RemoveFeature
                            | BuilderAction::RemoveImprovement
                            | BuilderAction::HarvestResource),
                        ) = contract.action
                    {
                        let action = if v
                            .remembered_plot(u.plot)
                            .is_some_and(|p| p.improvement.is_some())
                        {
                            BuilderAction::RemoveImprovement
                        } else {
                            action
                        };
                        if v.builder_action_yields(u.id, action).is_some() {
                            return Some(Command::Unit(UnitOrder::BuilderAction {
                                builder: u.id,
                                action,
                            }));
                        }
                    }
                    continue;
                }
                if let Some(other) = v.swap_partner_at(u.id, destination)
                    && v.can_swap_units(u.id, other)
                {
                    return Some(Command::Movement(MovementOrder::SwapUnits {
                        avoid_danger: false,
                        unit: u.id,
                        to: destination,
                    }));
                }
                let policy = c6_sim::movement::search::MovementPolicy::WORKER.avoiding(levels);
                let Some(path) = q.ordered(u.id, destination, policy) else {
                    activation.done.push(u.id);
                    continue;
                };
                let Some(stop) = path.iter().rfind(|a| a.turn == 0 && a.can_stop) else {
                    activation.done.push(u.id);
                    continue;
                };
                let Some(order) = movement(v, u, path) else {
                    activation.done.push(u.id);
                    continue;
                };
                if stop.plot != destination {
                    activation.done.push(u.id)
                }
                order
            };
            return Some(cmd);
        }
        None
    }

    // Homeland's resource search checks build charges, including engineers.
    // City construction contracts retain their own unit until released.
    pub(super) fn outside_order(
        &self,
        activation: &mut Activation,
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
        influence: &mut Influence,
    ) -> Option<Command> {
        if activation.homeland_pass().outside.is_none() {
            let mut orders = Vec::new();
            // Homeland reuses the previous request when no improvement qualifies.
            let mut previous = None;
            for (unit, u) in v.units_in_slot_order() {
                if u.charges == 0
                    || !v.rules().unit(u.kind).build_charges
                    || !activation.homeland_recruit(v, u)
                    || self.workers.iter().any(|c| c.builder == Some(unit))
                {
                    continue;
                }
                let Some(plot) = outside(v, u) else { continue };
                if plot != u.plot {
                    previous = Some((plot, None));
                } else if let Some(k) = v.first_improvement_site(plot) {
                    previous = Some((plot, Some(k)));
                }
                if let Some(request) = previous {
                    orders.push((unit, request));
                }
            }
            orders.reverse();
            activation.homeland_pass().outside = Some(orders);
        }
        while let Some((unit, (plot, improvement))) =
            activation.homeland_pass().outside.as_mut()?.pop()
        {
            let Some(u) = v
                .own_unit(unit)
                .filter(|u| activation.homeland_recruit(v, u))
            else {
                continue;
            };
            activation.done.push(unit);
            if let Some(improvement) = improvement {
                if v.legal_improvements(unit).contains(&improvement) {
                    return Some(Command::Unit(UnitOrder::ImproveTile {
                        builder: unit,
                        improvement,
                    }));
                }
            } else {
                let mut q = v.spatial_queries(std::mem::take(scratch));
                let danger = influence.get(&mut q);
                let order = q
                    .route_avoiding(unit, plot, danger, false)
                    .and_then(|path| movement(v, u, path));
                *scratch = q.into_scratch(None);
                if order.is_some() {
                    return order;
                }
            }
        }
        None
    }
}
