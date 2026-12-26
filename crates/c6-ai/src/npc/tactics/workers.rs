//! City-State builder operations. Work in the city hexspace is valued by
//! CityBuild. Homeland handles unassigned builders and resources beyond it.
use super::super::value::{amenity, housing, income, normalize};
use super::*;
use c6_core::{CityId, ImprovementKind, ResourceKind};
use c6_rules::ResourceClass;
use c6_sim::{BuilderAction, movement::Arrival};

struct Task {
    plot: PlotId,
    kind: ImprovementKind,
    repair: bool,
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

    fn task(
        &self,
        v: &PlayerView<'_>,
        plot: PlotId,
        kind: ImprovementKind,
        repair: bool,
    ) -> Option<Task> {
        let d = v.rules().improvement(kind);
        let yields = v.improvement_base_yields(plot, kind)?;
        // PSEUDOYIELD_IMPROVEMENT is +3 per turn. Value() uses the full
        // stream, unlike timed resource grants which deduct turn zero.
        let mut value = income(3 * 256 + normalize(yields), self.discount, self.turns);
        value += self.housing * d.housing_hundredths / 100;
        let k = v.remembered_plot(plot)?.resource;
        if k.is_some() {
            value += self.resource(v, k, repair);
        }
        if !repair {
            value -= self.charge
        }
        (value > 0).then_some(Task {
            plot,
            kind,
            repair,
            value,
        })
    }
}

fn tasks(v: &PlayerView<'_>, city: CityId) -> Vec<Task> {
    let mut jobs = vec![];
    let budget = Budget::new(v, city);
    for plot in v.worker_plots(city) {
        if let Some(k) = v.repairable_improvement(plot) {
            jobs.extend(budget.task(v, plot, k, true));
        } else {
            for k in v.worker_improvements_at(plot) {
                jobs.extend(budget.task(v, plot, k, false));
            }
        }
    }
    // Equal values retain the native city ring and improvement order.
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
    let mut best = None;
    for &arrival in q.reach(u.id, 1) {
        let p = arrival.plot;
        if p == u.plot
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
    movement(v, u, q.take_path_to(u.id, best?.arrival.plot)?)
}

fn work(v: &PlayerView<'_>, u: &Unit, k: ImprovementKind, repair: bool) -> Option<Command> {
    let builder = u.id;
    if repair {
        let action = BuilderAction::RepairImprovement;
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

fn plan(
    v: &PlayerView<'_>,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
    danger: &[u16],
) -> (Option<Command>, bool) {
    if danger[u.plot.index()] > 0 {
        return (flee(v, u, q, danger), true);
    }
    if u.charges == 0 {
        return (None, true);
    }
    // The city operation retains its builder on arrival so an outstanding
    // movement point can be spent executing the build on the same turn.
    for (city, _) in v.owned_cities() {
        for job in tasks(v, city) {
            if job.plot == u.plot {
                if let Some(cmd) = work(v, u, job.kind, job.repair) {
                    return (Some(cmd), true);
                }
                continue;
            }
            if let Some(path) = q.route(u.id, job.plot)
                && let Some(stop) = path.iter().rfind(|a| a.turn == 0 && a.can_stop)
                && danger[stop.plot.index()] == 0
                && let Some(cmd) = movement(v, u, path)
            {
                return (Some(cmd), stop.plot != job.plot);
            }
        }
    }
    if let Some(plot) = outside(v, u) {
        let cmd = if plot == u.plot {
            v.worker_improvements_at(plot)
                .first()
                .and_then(|&k| work(v, u, k, false))
        } else {
            q.route(u.id, plot).and_then(|path| movement(v, u, path))
        };
        return (cmd, true);
    }
    (None, true)
}

pub(super) fn choose(
    v: &PlayerView<'_>,
    u: &Unit,
    scratch: &mut SpatialScratch,
) -> (Option<Command>, bool) {
    let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
    let danger = q.take_movement_danger_for(|other| other.id == u.id);
    let result = plan(v, u, &mut q, &danger);
    *scratch = q.into_scratch(Some(danger));
    result
}
