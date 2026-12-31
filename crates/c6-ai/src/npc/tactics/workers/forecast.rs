use super::*;
use crate::npc::production::Military;
use crate::npc::{development::Research, value};
use c6_core::ResourceKind;

pub(super) struct Task {
    unlocked: bool,
    pub(super) plot: PlotId,
    pub(super) kind: ImprovementKind,
    pub(super) action: Option<BuilderAction>,
    pub(super) value: i32,
}

struct Budget<'a> {
    military: &'a Military,
    research: Research<'a>,
    cities: Vec<c6_view::ProductionForecast<'a>>,
    discount: i32,
    turns: i32,
    housing: value::Housing,
    full_housing: i32,
}

pub(in crate::npc) fn resource<'a>(
    v: &PlayerView<'_>,
    k: ResourceKind,
    start: i32,
    add: i32,
    cities: impl Iterator<Item = c6_view::ProductionForecast<'a>>,
) -> i32 {
    resource_at(
        v,
        k,
        start,
        add,
        cities,
        v.game_speed().inverse_q8(512),
        v.game_speed().adjust(100),
        None,
    )
}
pub(in crate::npc) fn resource_at<'a>(
    v: &PlayerView<'_>,
    k: ResourceKind,
    start: i32,
    add: i32,
    cities: impl Iterator<Item = c6_view::ProductionForecast<'a>>,
    discount: i32,
    turns: i32,
    military: Option<&Military>,
) -> i32 {
    let def = v.rules().resource(k);
    match def.class {
        ResourceClass::Luxury => {
            let min = income(384, discount, turns) - income(384, discount, start);
            if add > 0
                && v.congress_resolutions()
                    .iter()
                    .any(|r| r.target == c6_sim::state::congress::Target::Luxury(k) && !r.support)
            {
                return 0;
            }
            if v.luxury_supply(k)
                .is_some_and(|s| s.available() > if add < 0 { 1 } else { 0 })
            {
                return (if add < 0 { -min } else { min }).min(200 * 256);
            }
            if v.player().kind == c6_sim::state::PlayerKind::FreeCities {
                return min.min(200 * 256);
            }
            let mut cities: Vec<_> = cities.collect();
            cities.sort_by_key(|c| c.net_amenities());
            if add < 0 {
                cities.reverse()
            }
            let total: i32 = cities
                .into_iter()
                .take(def.amenities as usize)
                .map(|c| amenity(c, 1, discount, turns) - amenity(c, 1, discount, start))
                .sum();
            total.max(min).min(200 * 256)
        }
        ResourceClass::Strategic => {
            let player = v.player();
            let demand = v
                .rules()
                .units
                .iter()
                .filter(|u| {
                    u.prereq_resource == Some(k)
                        && military.map_or_else(
                            || {
                                v.trainable_unit_type(u.kind)
                                    && (player.has_unit_prerequisites(u)
                                        || u.prereq_tech.is_some_and(|t| {
                                            player.research_ballot.as_ref().is_some_and(|b| {
                                                b.techs
                                                    .iter()
                                                    .any(|row| row.id == t.index() && row.turns > 0)
                                            })
                                        }))
                            },
                            |m| m.tracked(v, u),
                        )
                        && !player.unit_obsolete(u)
                })
                .map(|u| i32::from(u.resource_cost) + 10 * i32::from(u.resource_upkeep))
                .max();
            let available = v.available_strategic_resource(k);
            let mut needed = demand.unwrap_or(0);
            let Some(balance) = v.net_military_supply(k) else {
                return 0;
            };
            if balance < 0 && available * 2 < needed {
                needed = needed.max(-balance)
            }
            if needed == 0 && demand.is_none() {
                return 0;
            }
            let quantity = if add > 0 {
                add.min(2 * needed - available).max(0)
            } else {
                add
            };
            // Eras.ChronologyIndex starts at one, unlike collection IDs.
            let mut price = 25 * 256 * (1 + player.era as i32) / needed.max(1);
            if available == 0 {
                price *= 2
            }
            if k == ResourceKind::Aluminum || k == ResourceKind::Uranium {
                price += 50 * 256
            }
            (quantity * value::fixed(price, discount, start)).min(800 * 256)
        }
        _ => 0,
    }
}
impl<'a> Budget<'a> {
    fn new(v: &'a PlayerView<'_>, military: &'a Military, city: CityId) -> Option<Self> {
        let (research, cities) = Research::forecasts(v);
        let housing =
            value::Housing::forecast(v, cities.iter().copied().find(|c| c.city().id == city)?);
        let discount = v.game_speed().inverse_q8(2 * 256);
        let turns = v.game_speed().adjust(100);
        Some(Self {
            military,
            research,
            cities,
            discount,
            turns,
            housing,
            full_housing: housing.value(1, discount, turns),
        })
    }

    fn task(
        &self,
        v: &PlayerView<'_>,
        plot: PlotId,
        kind: ImprovementKind,
        action: Option<BuilderAction>,
    ) -> Option<Task> {
        let m = v.remembered_plot(plot)?;
        let d = v.rules().improvement(kind);
        let start = d
            .prereq_tech
            .map_or(0, |t| self.research.tech(v, t))
            .max(d.prereq_civic.map_or(0, |c| self.research.civic(v, c)));
        if start >= self.turns {
            return None;
        }
        let unlocked = d.prereq_tech.is_none_or(|t| v.player().has_tech(t))
            && d.prereq_civic.is_none_or(|c| v.player().has_civic(c));
        if (m.improvement == kind && !m.improvement_pillaged)
            || (d.drought_vulnerable && v.drought_at(plot))
        {
            return Some(Task {
                unlocked,
                plot,
                kind,
                action,
                value: 0,
            });
        }
        let end = v.improvement_horizon(plot, self.turns)?;
        let mut value = if end <= start {
            0
        } else {
            let food = if end == self.turns {
                self.full_housing
            } else {
                self.housing.value(1, self.discount, end)
            } - self.housing.value(1, self.discount, start);
            value::improvement(v, plot, kind, self.discount, start, end, food)?
        };
        let repair = action == Some(BuilderAction::RepairImprovement);
        let clear = if action.is_some() && !repair {
            v.worker_clearance(plot, kind, true)?
        } else {
            vec![]
        };
        let action = clear.first().copied().or(action);
        if !repair {
            value -= value::fixed(
                v.builder_charge_cost(v.worker_type(kind)?) * 256,
                self.discount,
                start,
            );
            for &a in &clear {
                value += value::harvest(v, plot, a, self.discount, start, self.turns)?;
                if a == BuilderAction::RemoveImprovement {
                    if !m.improvement_pillaged {
                        value -= value::intact(
                            v,
                            || self.housing,
                            plot,
                            self.discount,
                            start,
                            self.turns,
                        )?;
                        if m.resource.is_some() {
                            value -= resource_at(
                                v,
                                m.resource,
                                start,
                                -1,
                                self.cities.iter().copied(),
                                self.discount,
                                self.turns,
                                Some(self.military),
                            )
                        }
                    }
                }
            }
        }
        if m.resource.is_some() && !clear.contains(&BuilderAction::HarvestResource) {
            let def = v.rules().resource(m.resource);
            let add = if !repair && def.class == ResourceClass::Strategic {
                let rate = def.extraction * 256;
                (income(rate, self.discount, self.turns) - income(rate, self.discount, start)) / 256
            } else {
                1
            };
            value += resource_at(
                v,
                m.resource,
                start,
                add,
                self.cities.iter().copied(),
                self.discount,
                self.turns,
                Some(self.military),
            );
        }
        Some(Task {
            unlocked,
            plot,
            kind,
            action,
            value,
        })
    }
    fn sites(&self, v: &PlayerView<'_>, plot: PlotId) -> Vec<Task> {
        let mut jobs = Vec::new();
        let (direct, clear) = v.worker_prospects(plot);
        if let Some(k) = v.repairable_improvement(plot) {
            jobs.extend(self.task(v, plot, k, Some(BuilderAction::RepairImprovement)))
        }
        for &k in &direct {
            jobs.extend(self.task(v, plot, k, None))
        }
        if let Some((a, kinds)) = clear {
            for k in kinds {
                if !direct.contains(&k) {
                    jobs.extend(self.task(v, plot, k, Some(a)))
                }
            }
        }
        jobs
    }
}

// CityBuild::AnalyzeCityPlots seeds the first resource without setting
// bestAdjacency. Later candidates compete against zero until one replaces it.
pub(in crate::npc) fn best_purchase(
    v: &PlayerView<'_>,
    military: &Military,
    city: CityId,
) -> Option<PlotId> {
    let mut best = None;
    let mut value = 0;
    let mut budget = None;
    for p in v.city_radius(city) {
        let Some(m) = v.remembered_plot(p) else {
            continue;
        };
        if m.resource.is_none() || m.owner().is_some() || v.npc_plot_price(city, p).is_none() {
            continue;
        }
        if let Some((_, feature)) = best {
            let kind = v.rules().resource(m.resource).improvement_on(m.terrain);
            let next = if kind.is_some() && v.rules().content.improvement_enabled(kind) {
                budget
                    .get_or_insert_with(|| Budget::new(v, military, city))
                    .as_ref()
                    .and_then(|b| b.task(v, p, kind, None))
                    .map_or(0, |t| t.value.max(0))
            } else {
                0
            };
            if !(feature && m.feature == c6_rules::Feature::None) && next <= value {
                continue;
            }
            value = next;
        }
        best = Some((p, m.feature != c6_rules::Feature::None));
    }
    best.map(|(p, _)| p)
}

/// AnalyzeTerrain chooses a type before GetBestLocationFor selects the
/// actual work site. An unlocked winner excludes all later locked types.
pub(super) fn plan(
    v: &PlayerView<'_>,
    military: &Military,
    city: CityId,
    exclude: Option<PlotId>,
) -> Option<Task> {
    let budget = Budget::new(v, military, city)?;
    let mut best = None;
    let mut jobs = vec![];
    for p in v.worker_plots(city) {
        if Some(p) == exclude || queued(v, p) {
            continue;
        }
        let sites = budget.sites(v, p);
        if let Some(job) = sites
            .iter()
            .filter(|j| j.value >= 0)
            .max_by_key(|j| (j.value, std::cmp::Reverse(j.kind.index())))
            && best.is_none_or(|(_, unlocked, value): (_, bool, _)| {
                !unlocked || job.unlocked && job.value > value
            })
        {
            best = Some((job.kind, job.unlocked, job.value));
        }
        jobs.extend(sites)
    }
    let (kind, _, _) = best?;
    jobs.into_iter()
        .rev()
        .filter(|j| j.kind == kind && j.value > 0)
        .max_by_key(|j| j.value)
}

pub(super) fn queued(v: &PlayerView<'_>, plot: PlotId) -> bool {
    use c6_sim::state::ProductionItem::*;
    v.owned_cities().any(|(_, c)| {
        c.queue
            .iter()
            .any(|q| matches!(q.item,District{plot:p,..}|Wonder{plot:p,..} if p==plot))
    })
}
