//! City-State builder operations. Work in the city hexspace is valued by
//! CityBuild. Homeland handles unassigned builders and resources beyond it.
use super::super::value::{amenity, housing, income};
use super::*;
use c6_core::{CityId, ImprovementKind, ResourceKind};
use c6_rules::ResourceClass;
use c6_sim::{BuilderAction, movement::Arrival};

mod forecast;
use forecast::Task;

fn outside(v: &PlayerView<'_>, u: &Unit) -> Option<PlotId> {
    (0..=10)
        .flat_map(|radius| v.ring(u.plot, radius))
        .find(|&p| {
            let Some(owner) = v.visible_owning_city(p) else {
                return false;
            };
            let Some(m) = v.remembered_plot(p) else {
                return false;
            };
            m.owner() == Some(v.actor())
                && m.improvement.is_none()
                && m.resource.is_some()
                && {
                    let k = m.resource;
                    matches!(
                        v.rules().resource(k).class,
                        ResourceClass::Luxury | ResourceClass::Strategic
                    )
                }
                && v.owned_cities()
                    .any(|(id, c)| id == owner && v.distance(c.plot, p) >= 4)
        })
}

#[derive(Clone, Copy)]
struct Shelter {
    arrival: Arrival,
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

fn flee(
    v: &PlayerView<'_>,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
    danger: &[u16],
) -> Option<Command> {
    let goal = safest_plot(v, u, q, danger, &[])?;
    movement(v, u, q.take_path_to(u.id, goal)?)
}
pub(super) fn safest_plot(
    v: &PlayerView<'_>,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
    danger: &[u16],
    used: &[PlotId],
) -> Option<PlotId> {
    safest_towards(v, u, q, danger, used, None)
}

pub(super) fn safest_towards(
    v: &PlayerView<'_>,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
    danger: &[u16],
    used: &[PlotId],
    goal: Option<PlotId>,
) -> Option<PlotId> {
    let fighter = v.observed_weapon(u.id, AttackMode::Melee).unwrap_or(0) > 0;
    let unguarded = u.escort.is_none() && v.rules().unit(u.kind).melee == 0;
    let mut best = None;
    for &arrival in q.reach(u.id, 1) {
        let p = arrival.plot;
        if p == u.plot
            || used.contains(&p)
            || arrival.turn != 0
            || !arrival.can_stop
            || v.fallout(p).is_some_and(|n| n > 0)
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

fn work(
    v: &PlayerView<'_>,
    u: &Unit,
    k: ImprovementKind,
    action: Option<BuilderAction>,
) -> Option<Command> {
    let builder = u.id;
    if let Some(action) = action {
        v.builder_action_yields(builder, action)?;
        Some(Command::Unit(UnitOrder::BuilderAction { builder, action }))
    } else {
        v.legal_improvements(builder)
            .contains(&k)
            .then_some(Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: k,
            }))
    }
}

/// One improvement event per city. Other seats' trees stay alive while this
/// seat acts. A cleared plot stays reserved until its construction stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Contract {
    owner: PlayerId,
    city: CityId,
    builder: Option<UnitId>,
    plot: PlotId,
    kind: ImprovementKind,
    action: Option<BuilderAction>,
    finished: Option<u32>,
    value: i32,
    since: u32,
}

impl Contract {
    fn new(v: &PlayerView<'_>, city: CityId, job: &Task) -> Self {
        Self {
            owner: v.actor(),
            city,
            builder: None,
            plot: job.plot,
            kind: job.kind,
            action: job.action,
            finished: None,
            value: job.value,
            since: v.turn(),
        }
    }
    fn active(self, v: &PlayerView<'_>) -> bool {
        if self.owner != v.actor() {
            return true;
        }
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
        let (direct, clearing) = v.worker_prospects(self.plot);
        match self.action {
            None => direct.contains(&self.kind),
            Some(BuilderAction::RepairImprovement) => {
                v.repairable_improvement(self.plot) == Some(self.kind)
            }
            Some(action) => {
                clearing.is_some_and(|(a, kinds)| a == action && kinds.contains(&self.kind))
            }
        }
    }

    fn ready(self, v: &PlayerView<'_>) -> bool {
        match self.action {
            None => v.worker_improvements_at(self.plot).contains(&self.kind),
            Some(BuilderAction::RepairImprovement) => {
                v.repairable_improvement(self.plot) == Some(self.kind)
            }
            Some(action) => v
                .worker_clearing(self.plot)
                .is_some_and(|(a, kinds)| a == action && kinds.contains(&self.kind)),
        }
    }
}
impl Activation {
    pub fn worker_goals(&self, v: &PlayerView<'_>) -> Vec<(ImprovementKind, PlotId, i32)> {
        self.workers
            .iter()
            .filter(|c| c.owner == v.actor() && c.finished.is_none() && c.active(v))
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
            .find(|c| c.owner == v.actor() && c.city == city && c.finished.is_none() && c.active(v))
            .map(|c| (c.plot, c.value))
    }
    pub(in crate::npc) fn reserve_worker(
        &mut self,
        v: &PlayerView<'_>,
        city: CityId,
        district: Option<PlotId>,
    ) {
        self.workers.retain_mut(|c| {
            if c.owner != v.actor() || c.city != city {
                return true;
            }
            if !c.active(v) || Some(c.plot) == district {
                return false;
            }
            if c.finished.is_some() {
                return true;
            }
            let d = v.rules().improvement(c.kind);
            let p = v.player();
            let waiting = d.prereq_tech.is_some_and(|t| !p.has_tech(t))
                || d.prereq_civic.is_some_and(|k| !p.has_civic(k));
            let working = if waiting {
                d.prereq_tech.is_some() && d.prereq_tech == p.current_tech
                    || d.prereq_civic.is_some() && d.prereq_civic == p.current_civic
            } else {
                c.builder.is_some_and(|u| v.own_unit(u).is_some())
                    || v.owned_cities().any(|(id, city)| {
                        id == c.city
                            && city
                                .active_order()
                                .is_some_and(|o| o.item.unit() == Some(v.stock_ids().builder))
                    })
            };
            if working {
                c.since = v.turn()
            }
            v.turn().saturating_sub(c.since) < if waiting { 10 } else { 8 }
        });
        if !self
            .workers
            .iter()
            .any(|c| c.owner == v.actor() && c.city == city)
            && let Some(job) = forecast::plan(v, city, district)
        {
            self.workers.push(Contract::new(v, city, &job));
        }
    }

    pub(in crate::npc) fn builder_request(&self, v: &PlayerView<'_>, city: CityId) -> Option<i32> {
        let (_, score) = self.reservation(v, city)?;
        let builder = v.stock_ids().builder;
        if v.owned_units().any(|(id, u)| {
            u.kind == builder
                && u.charges > 0
                && !self
                    .workers
                    .iter()
                    .any(|c| c.owner == v.actor() && c.city != city && c.builder == Some(id))
        }) || v
            .owned_cities()
            .any(|(_, c)| c.queue.iter().any(|o| o.item.unit() == Some(builder)))
        {
            return None;
        }
        Some(score)
    }

    pub(super) fn choose_worker(
        &mut self,
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        self.workers.retain(|contract| contract.active(v));
        let mut builders: Vec<_> = v
            .owned_units()
            .filter_map(|(id, u)| {
                (u.kind == v.stock_ids().builder
                    && u.charges > 0
                    && !u.movement.is_zero()
                    && self.available(id))
                .then_some(u)
            })
            .collect();
        if builders.is_empty() {
            return None;
        }
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let danger = q.take_movement_danger_for(|u| u.kind == v.stock_ids().builder);
        let result = self.assign(v, &mut builders, &mut q, &danger);
        *scratch = q.into_scratch(Some(danger));
        result
    }

    fn assign(
        &mut self,
        v: &PlayerView<'_>,
        builders: &mut Vec<&Unit>,
        q: &mut SpatialQueries<'_>,
        danger: &[u16],
    ) -> Option<Command> {
        // Re-read observed threats before retaining the last turn's goal.
        for &u in builders.iter() {
            if danger[u.plot.index()] > 0 {
                self.workers
                    .retain(|c| c.owner != v.actor() || c.builder != Some(u.id));
                self.done.push(u.id);
                if let Some(cmd) = flee(v, u, q, danger) {
                    return Some(cmd);
                }
            }
        }
        builders.retain(|u| self.available(u.id));
        if builders.is_empty() {
            return None;
        }
        for (city, _) in v.owned_cities() {
            let existing = self
                .workers
                .iter()
                .position(|c| c.owner == v.actor() && c.city == city);
            let mut contract = if let Some(index) = existing {
                if self.workers[index].finished.is_some() {
                    continue;
                }
                self.workers.remove(index)
            } else {
                continue;
            };
            if !contract.ready(v) {
                self.workers.push(contract);
                continue;
            }
            let bound = contract
                .builder
                .and_then(|id| v.own_unit(id))
                .filter(|u| u.kind == v.stock_ids().builder && u.charges > 0);
            // FindUnitsEvaluator keeps the first available unit on a tie.
            let Some(u) = bound.or_else(|| {
                builders
                    .iter()
                    .copied()
                    .filter(|u| {
                        !self
                            .workers
                            .iter()
                            .any(|c| c.owner == v.actor() && c.builder == Some(u.id))
                    })
                    .min_by_key(|u| v.distance(u.plot, contract.plot))
            }) else {
                self.workers.push(contract);
                continue;
            };
            if !self.available(u.id) || u.movement.is_zero() {
                self.workers.push(contract);
                continue;
            }
            contract.builder = Some(u.id);
            let cmd = if contract.plot == u.plot {
                let Some(order) = work(v, u, contract.kind, contract.action) else {
                    continue;
                };
                self.done.push(u.id);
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
                let Some(path) = q.route(u.id, contract.plot) else {
                    continue;
                };
                let Some(stop) = path.iter().rfind(|a| a.turn == 0 && a.can_stop) else {
                    continue;
                };
                if danger[stop.plot.index()] > 0 {
                    continue;
                }
                let Some(order) = movement(v, u, path) else {
                    continue;
                };
                if stop.plot != contract.plot {
                    self.done.push(u.id)
                }
                order
            };
            self.workers.push(contract);
            return Some(cmd);
        }
        for &u in builders.iter() {
            if self
                .workers
                .iter()
                .any(|c| c.owner == v.actor() && c.builder == Some(u.id))
            {
                continue;
            }
            self.done.push(u.id);
            let Some(plot) = outside(v, u) else { continue };
            let cmd = if plot == u.plot {
                v.worker_improvements_at(plot)
                    .first()
                    .and_then(|&k| work(v, u, k, None))
            } else {
                q.route(u.id, plot).and_then(|path| movement(v, u, path))
            };
            if cmd.is_some() {
                return cmd;
            }
        }
        None
    }
}
