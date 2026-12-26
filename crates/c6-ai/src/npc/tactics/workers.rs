//! City-State builder operations. Work in the city hexspace is valued by
//! CityBuild. Homeland handles unassigned builders and resources beyond it.
use super::super::value::{amenity, housing, income};
use super::*;
use c6_core::{CityId, ImprovementKind, ResourceKind};
use c6_rules::ResourceClass;
use c6_sim::{BuilderAction, movement::Arrival};

struct Task {
    plot: PlotId,
    kind: ImprovementKind,
    action: Option<BuilderAction>,
    value: i32,
}

struct Budget {
    discount: i32,
    turns: i32,
    charge: i32,
    housing: i32,
}

impl Budget {
    fn new(v: &PlayerView<'_>, city: CityId) -> Self {
        let discount = v.game_speed().inverse_q8(2 * 256);
        let turns = v.game_speed().adjust(100);
        Self {
            discount,
            turns,
            charge: v.builder_charge_cost() * 256,
            housing: housing(v, city, 1, discount, turns),
        }
    }

    fn resource(&self, v: &PlayerView<'_>, k: ResourceKind, repair: bool) -> i32 {
        let def = v.rules().resource(k);
        let Self {
            discount, turns, ..
        } = *self;
        match def.class {
            ResourceClass::Luxury => {
                let min = income(384, discount, turns) - 384;
                if v.luxury_supply(k).is_some_and(|s| s.available() > 0) {
                    return min.min(200 * 256);
                }
                let mut cities: Vec<_> = v.owned_cities().map(|(c, _)| c).collect();
                cities.sort_by_key(|&id| v.city_net_amenities(id));
                let total: i32 = cities
                    .into_iter()
                    .take(def.amenities as usize)
                    .map(|c| amenity(v, c, 1, discount, turns))
                    .sum();
                total.max(min).min(200 * 256)
            }
            ResourceClass::Strategic => {
                let player = v.player();
                let Some(needed) = v
                    .rules()
                    .units
                    .iter()
                    .filter(|u| {
                        u.prereq_resource == Some(k)
                            && u.trainable()
                            && !u.flags.major_civ_only
                            && (!u.flags.unique || player.unique_units.contains(u.kind.index()))
                            && u.prereq_tech.is_none_or(|t| player.has_tech(t))
                            && u.prereq_civic.is_none_or(|c| player.has_civic(c))
                            && !u.obsolete_tech.is_some_and(|t| player.has_tech(t))
                    })
                    .map(|u| i32::from(u.resource_cost) + 10 * i32::from(u.resource_upkeep))
                    .max()
                else {
                    return 0;
                };
                let available = v.available_strategic_resource(k);
                let extracted = if repair {
                    1
                } else {
                    (income(def.extraction * 256, discount, turns) - def.extraction * 256) / 256
                };
                let quantity = extracted.min(2 * needed - available).max(0);
                let mut price = 25 * 256 * player.era as i32 / needed.max(1);
                if available == 0 {
                    price *= 2
                }
                if k == v.stock_ids().aluminum || k == v.stock_ids().uranium {
                    price += 50 * 256
                }
                (quantity * price).min(800 * 256)
            }
            _ => 0,
        }
    }

    fn developed(
        &self,
        v: &PlayerView<'_>,
        city: CityId,
        plot: PlotId,
        kind: ImprovementKind,
    ) -> Option<i32> {
        let horizon = v.improvement_horizon(plot, self.turns)?;
        if horizon <= 0 {
            return Some(0);
        }
        let food = if horizon == self.turns {
            self.housing
        } else {
            housing(v, city, 1, self.discount, horizon)
        };
        super::super::value::improvement(v, plot, kind, self.discount, 0, horizon, food)
    }

    fn task(
        &self,
        v: &PlayerView<'_>,
        city: CityId,
        plot: PlotId,
        kind: ImprovementKind,
        action: Option<BuilderAction>,
        credit: i32,
    ) -> Option<Task> {
        let m = v.remembered_plot(plot)?;
        let mut value = self.developed(v, city, plot, kind)? + credit;
        let repair = action == Some(BuilderAction::RepairImprovement);
        if !repair {
            value -= self.charge
        }
        if action == Some(BuilderAction::RemoveImprovement) {
            if kind == m.improvement {
                return None;
            }
            if !m.improvement_pillaged {
                value -= super::super::value::intact(v, city, plot, self.discount, 0, self.turns)?;
            }
        }
        if m.resource.is_some() && action != Some(BuilderAction::HarvestResource) {
            value += self.resource(v, m.resource, repair);
        }
        (value > 0).then_some(Task {
            plot,
            kind,
            action,
            value,
        })
    }
}

fn tasks(v: &PlayerView<'_>, city: CityId) -> Vec<Task> {
    let mut jobs = vec![];
    let budget = Budget::new(v, city);
    for plot in v.worker_plots(city) {
        if let Some(k) = v.repairable_improvement(plot) {
            jobs.extend(budget.task(v, city, plot, k, Some(BuilderAction::RepairImprovement), 0));
        }
        let direct = v.worker_improvements_at(plot);
        for &k in &direct {
            jobs.extend(budget.task(v, city, plot, k, None, 0));
        }
        if let Some((action, kinds)) = v.worker_clearing(plot)
            && let Some(delta) =
                super::super::value::harvest(v, plot, action, budget.discount, 0, budget.turns)
        {
            for k in kinds {
                if !direct.contains(&k) {
                    jobs.extend(budget.task(v, city, plot, k, Some(action), delta));
                }
            }
        }
    }
    jobs.sort_by_key(|t| std::cmp::Reverse(t.value));
    jobs
}

/// City production and field orders must agree about positive work.
pub(crate) fn best_task(v: &PlayerView<'_>, city: CityId) -> Option<(PlotId, i32)> {
    tasks(v, city).first().map(|t| (t.plot, t.value))
}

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
}

impl Shelter {
    // InfluenceMap::GetSafestMovePlotFor has asymmetric comparisons.
    // In particular, two safe stops prefer spending more movement.
    fn beats(self, last: Self, alone: bool) -> bool {
        if alone && !last.arrival.embarked && self.arrival.embarked && self.danger > 0 {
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
        };
        if best.is_none_or(|old| candidate.beats(old, u.escort.is_none())) {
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
                let jobs = tasks(v, city);
                let Some(job) = jobs.first() else { continue };
                Contract::new(v, city, job)
            };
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
