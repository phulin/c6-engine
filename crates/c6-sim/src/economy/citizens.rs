//! City workers and specialists. Each occupied job contributes the plot
//! yield once. The city center contributes separately without using population.
use crate::WorldMut;
use crate::state::{CitizenFocus, City, FocusDirective, FocusYield, GameState};
use c6_core::EntityId;
use c6_core::{CityId, PlayerId, PlotId, Yields};
use c6_rules::DistrictRole;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Jobs {
    pub(super) capacity: u8,
    pub(super) yields: Yields,
}

// The capacity and per-worker yield use distinct XP2 rules. Pillaging a
// building removes its slot. Its per-specialist yield row still applies
// to remaining workers in the district.
pub(super) fn specialists(s: &GameState, p: PlotId) -> Option<Jobs> {
    let r = s.rules();
    let d = s.districts().get(s.board().district(p)?)?;
    let def = r.district(d.kind);
    if def.role == DistrictRole::Center {
        return None;
    }
    if !d.completed {
        return Some(Jobs::default());
    }
    let city = s.cities().get(d.city)?;
    let mut jobs = Jobs {
        capacity: def.citizen_slots,
        yields: def.citizen_yields,
    };
    for i in city.buildings.iter_ones() {
        let building = &r.buildings[i];
        if !city.building_plot(building.kind).map_or_else(
            || building.district == d.kind || Some(building.district) == def.replaces,
            |site| site == p,
        ) {
            continue;
        }
        jobs.yields += building.citizen_yields;
        if !city.pillaged_buildings.contains(i) {
            jobs.capacity += building.citizen_slots;
        }
    }
    if d.pillaged {
        jobs.capacity = 0;
    }
    Some(jobs)
}

fn jobs(s: &GameState, c: &City, p: PlotId) -> Option<Jobs> {
    if p == c.plot || s.board().city_owner(p) != Some(c.id) {
        return None;
    }
    s.tile(p).jobs()
}

pub(crate) fn can_work(s: &GameState, c: &City, p: PlotId) -> bool {
    jobs(s, c, p).is_some()
}

fn count(plots: &[PlotId], p: PlotId) -> u8 {
    plots.iter().filter(|&&plot| plot == p).count() as u8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManagedPlot {
    pub plot: PlotId,
    pub capacity: u8,
    pub workers: u8,
    pub locked: u8,
    pub yields: Yields,
}

/// The recipient must already border the tile. Another city center
/// reserves its first ring, including when it belongs to a third city.
pub fn can_swap(s: &GameState, actor: PlayerId, destination: CityId, plot: PlotId) -> bool {
    let r = s.rules();
    let Some(target) = s.cities().get(destination).filter(|c| c.owner == actor) else {
        return false;
    };
    let b = s.board();
    if plot.index() >= b.plot_count()
        || b.owner(plot) != Some(actor)
        || b.improvement(plot)
            .is_some_and(|k| r.improvement(k).one_per_city)
        || b.has_structure(plot)
        || r.industry
            .as_ref()
            .is_some_and(|i| b.improvement(plot).is_some_and(|k| i.enterprise(k)))
        || b.geometry().distance(target.plot, plot) > super::CITY_WORK_RADIUS
    {
        return false;
    }
    let Some(from) = b.city_owner(plot).and_then(|id| s.cities().get(id)) else {
        return false;
    };
    if from.id == destination
        || from.owner != actor
        || from.occupied
        || s.pending_capture().is_some_and(|c| c.city == from.id)
    {
        return false;
    }
    let mut adjacent = false;
    for n in b
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if b.city_owner(n) == Some(destination) {
            adjacent = true;
        } else if s.city_at_plot(n).is_some() {
            return false;
        }
    }
    adjacent
}

pub fn managed_plots(s: &GameState, actor: PlayerId, id: CityId) -> Option<Vec<ManagedPlot>> {
    let city = s.cities().get(id).filter(|c| c.owner == actor)?;
    Some(
        s.city_plots(city.id)
            .filter_map(|plot| {
                if plot == city.plot {
                    return Some(ManagedPlot {
                        plot,
                        capacity: 0,
                        workers: 1,
                        locked: 0,
                        yields: super::city_center_yields(s, plot, actor),
                    });
                }
                let slot = jobs(s, city, plot)?;
                Some(ManagedPlot {
                    plot,
                    capacity: slot.capacity,
                    workers: count(&city.worked_plots, plot),
                    locked: count(&city.locked_plots, plot),
                    yields: slot.yields,
                })
            })
            .collect(),
    )
}

/// A click adds one lock, then cycles to zero once all local jobs or
/// all citizens available to this plot have been committed.
pub fn next_lock(s: &GameState, actor: PlayerId, id: CityId, plot: PlotId) -> Option<u8> {
    let c = s.cities().get(id).filter(|c| c.owner == actor)?;
    let b = s.board();
    if plot.index() >= b.plot_count()
        || b.geometry().distance(c.plot, plot) > super::CITY_WORK_RADIUS
    {
        return None;
    }
    // Pillage can close the last slot before the next full assignment.
    // ForceWorkerToPlot still compares the old lock with capacity zero
    // and reallocates the city's workers. Only offer that reset while
    // workers remain there, never a new assignment to a closed site.
    let capacity = match jobs(s, c, plot) {
        Some(job) => job.capacity,
        None if c.worked_plots.contains(&plot) => 0,
        None => return None,
    };
    let here = count(&c.locked_plots, plot);
    let other = c.locked_plots.len() - here as usize;
    let available = (c.population as usize).saturating_sub(other);
    (available > 0).then_some(if here >= capacity || here as usize >= available {
        0
    } else {
        here + 1
    })
}

pub(crate) fn lock(w: &mut WorldMut<'_>, id: CityId, plot: PlotId, n: u8) {
    w.set_city_plot_lock_count(id, plot, n);
    reassign_citizens(w, id);
}

#[derive(Clone, Copy, Debug, Default)]
struct Score {
    food: i32,
    favored: i32,
    other: i32,
}
impl Score {
    fn new(y: Yields, focus: CitizenFocus) -> Self {
        let mut score = Self {
            food: y.food / 100,
            ..Self::default()
        };
        for (kind, n, weight) in [
            (FocusYield::Food, y.food, 2),
            (FocusYield::Production, y.production, 2),
            (FocusYield::Gold, y.gold, 1),
            (FocusYield::Science, y.science, 2),
            (FocusYield::Culture, y.culture, 2),
            (FocusYield::Faith, y.faith, 2),
        ] {
            if !focus.contains(FocusDirective::Disfavor(kind)) {
                let target = if focus.contains(FocusDirective::Favor(kind)) {
                    &mut score.favored
                } else {
                    &mut score.other
                };
                *target += n / 100 * weight;
            }
        }
        score
    }
    fn plus(self, rhs: Self) -> Self {
        Self {
            food: self.food + rhs.food,
            favored: self.favored + rhs.favored,
            other: self.other + rhs.other,
        }
    }
    fn beats(self, other: Self, needed: i32) -> bool {
        (other.food < needed && self.food >= needed)
            || (self.favored, self.other) > (other.favored, other.other)
    }
}

// XP2 compares whole bundles of jobs. A candidate that first reaches
// subsistence wins, and other comparisons use favored then ordinary
// yields. A strict comparison preserves the earlier plot on a tie.
fn allocate(worked: &mut Vec<PlotId>, slots: &[(PlotId, Score)], available: usize, needed: i32) {
    let n = available.min(slots.len());
    if n == 0 {
        return;
    }
    if n == 1 {
        let mut best = Score::default();
        let mut winner = None;
        for &(plot, score) in slots {
            if score.beats(best, needed) {
                best = score;
                winner = Some(plot);
            }
        }
        worked.extend(winner);
        return;
    }
    if needed == 0 {
        // The dynamic program prefers earlier ties, then backtracks in
        // reverse slot order. Zero scores never beat the empty bundle.
        let mut indices: Vec<_> = (0..slots.len())
            .filter(|&i| {
                let score = slots[i].1;
                (score.favored, score.other) > (0, 0)
            })
            .collect();
        indices.sort_by_key(|&i| std::cmp::Reverse((slots[i].1.favored, slots[i].1.other)));
        indices.truncate(n);
        indices.sort_unstable();
        worked.extend(indices.into_iter().rev().map(|i| slots[i].0));
        return;
    }
    let mut best = vec![Score::default(); n + 1];
    let mut taken = vec![false; slots.len() * n];
    for (i, &(_, score)) in slots.iter().enumerate() {
        for j in (1..=n).rev() {
            let candidate = best[j - 1].plus(score);
            if candidate.beats(best[j], needed) {
                best[j] = candidate;
                taken[i * n + j - 1] = true;
            }
        }
    }
    let mut j = n;
    for i in (0..slots.len()).rev() {
        if taken[i * n + j - 1] {
            worked.push(slots[i].0);
            j -= 1;
            if j == 0 {
                break;
            }
        }
    }
}

pub fn reassign_citizens(w: &mut WorldMut<'_>, id: CityId) {
    assign(w, id, None, false);
}

pub(crate) fn founding_assignment(w: &mut WorldMut<'_>, id: CityId) {
    // Placement::Set assigns citizens before AllCities receives OnCityBuilt.
    // Do not reuse this choice once the city's plot effects attach.
    assign(w, id, None, true);
}

pub(crate) fn population_changed(w: &mut WorldMut<'_>, id: CityId, previous: u16) {
    let Some(c) = w.state().cities().get(id) else {
        return;
    };
    // RemoveAllCitizenWorkers clamps a deficit to zero even if surplus
    // locks survived. ChangeNumCitizens adds the population delta to this
    // idle pool. Growth can therefore fill another job before a full reset.
    let idle = usize::from(previous).saturating_sub(c.worked_plots.len());
    let available = (idle + usize::from(c.population)).checked_sub(usize::from(previous));
    crate::diplomacy::agendas::districts::changed(w, c.owner);
    crate::diplomacy::agendas::population_changed(w);
    if available != Some(0) {
        assign(w, id, available, false);
    }
}

// Plot edits discard the solution when jobs change. Growth can fill
// additional jobs between full solves, so keep the original result.
pub(crate) struct Assignment {
    population: u16,
    focus: CitizenFocus,
    locked: Vec<PlotId>,
    needed: Option<i32>,
    worked: Vec<PlotId>,
}

fn food_needed(s: &GameState, c: &City, locked: &[PlotId]) -> i32 {
    // FixedPoint::AsInt floors the signed surplus before negation.
    let food = super::yields::food_surplus(s, c, locked);
    (-(food >> 8)).max(0) as i32
}

/// None reallocates all workers. Some(n) fills up to n additional jobs.
fn assign(w: &mut WorldMut<'_>, id: CityId, additional: Option<usize>, founding: bool) {
    // TryAssignAllWorkers updates the neighbors of every working plot.
    if let Some(city) = w.state().cities().get(id) {
        w.update_appeal(city.plot, 4);
    }
    let keep = additional.is_some();
    let s = w.state();
    let Some(c) = s.cities().get(id) else {
        return;
    };
    let pop = c.population as usize;
    let focus = c.citizen_focus;
    let full = !keep && !founding;
    if full
        && let Some(last) = &s.derived().assignments[id.index()]
        && last.population == c.population
        && last.focus == focus
        && last.locked == c.locked_plots
        && last
            .needed
            .is_none_or(|n| n == food_needed(s, c, &last.locked))
    {
        if c.worked_plots != last.worked {
            let worked = last.worked.clone();
            w.set_city_worked_plots(id, worked);
        }
        return;
    }
    // TryAssignAllWorkers preserves existing jobs, even when the harvest
    // that grew the city just removed the last yield on a worked tile.
    let mut locked = if keep {
        c.locked_plots.clone()
    } else {
        Vec::with_capacity(c.locked_plots.len().min(pop))
    };
    let mut worked = if keep {
        c.worked_plots.clone()
    } else {
        Vec::with_capacity(pop.min(36))
    };
    let mut slots = Vec::with_capacity(c.territory.len().min(36));
    for plot in s.job_sites(id) {
        let job = s.tile(plot).jobs().unwrap();
        let forced = count(&c.locked_plots, plot).min(job.capacity);
        let existing = if keep {
            count(&c.worked_plots, plot)
        } else {
            locked.extend(std::iter::repeat_n(plot, forced as usize));
            worked.extend(std::iter::repeat_n(plot, forced as usize));
            forced
        };
        // TryAssignAllWorkers deducts both GetPlotWorkers (which includes
        // locks) and GetPlotForcedWorkers from the specialist capacity.
        let open = job.capacity.saturating_sub(existing).saturating_sub(forced);
        if open > 0 {
            let mut yields = job.yields;
            if founding && !s.board().has_structure(plot) {
                use c6_rules::{BeliefKind, Channel, ModifierSource, TargetKind};
                let mut ctx = crate::modifiers::Evaluation::for_player(s, c.owner);
                ctx.plot = Some(plot);
                let pending = ctx
                    .matching(TargetKind::Plot, Channel::YieldFlat)
                    .filter(|m| {
                        matches!(
                            m.source,
                            ModifierSource::Belief(_, BeliefKind::Pantheon)
                                | ModifierSource::Wonder(c6_core::WonderKind::HueyTeocalli)
                        )
                    });
                yields -= ctx.sum_entries(pending, None);
            }
            let score = Score::new(yields, focus);
            slots.extend(std::iter::repeat_n((plot, score), open as usize));
        }
    }
    let excess = !keep && locked.len() > pop;
    if excess {
        // XP2 RemoveAllCitizenWorkers stops after the first occupied
        // plot, even if a bulk loss leaves a deficit. The next full
        // reassignment handles any remaining excess locks.
        let first = count(&locked, locked[0]) as usize;
        locked.drain(..first.min(locked.len() - pop));
        worked.clone_from(&locked);
    }
    let available = additional.unwrap_or_else(|| pop.saturating_sub(worked.len()));
    let needed = (available > 0 && !slots.is_empty()).then(|| food_needed(s, c, &worked));
    if let Some(needed) = needed {
        allocate(&mut worked, &slots, available, needed);
    }
    let changed = c.worked_plots != worked || c.locked_plots != locked;
    // Removing excess locks changed the inputs after the slots were built.
    if full && !excess {
        w.remember_assignment(
            id,
            Assignment {
                population: c.population,
                focus,
                locked: locked.clone(),
                needed,
                worked: worked.clone(),
            },
        );
    }
    if changed {
        w.set_city_workers(id, worked, locked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::CitizenFocus;

    #[test]
    fn full_assignment_reuses_the_solution_until_inputs_change() {
        let mut state = crate::Simulator::new_stock(Default::default())
            .unwrap()
            .snapshot();
        let mut runtime = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut runtime);
        let actor = PlayerId::new(0);
        let settler = *w
            .players()
            .get(actor)
            .unwrap()
            .units
            .iter()
            .find(|&&u| w.unit(u).kind == c6_core::UnitKind::Settler)
            .unwrap();
        let center = crate::lifecycle::can_found_city(w.state(), actor, settler).unwrap();
        let id = crate::lifecycle::apply_found_city(&mut w, actor, settler, center, String::new());
        reassign_citizens(&mut w, id);
        let first = w.cities().get(id).unwrap().worked_plots.clone();
        let saved = w.state().derived().assignments[id.index()].clone().unwrap();
        let other = w
            .state()
            .city_plots(id)
            .find(|&p| !first.contains(&p) && can_work(w.state(), w.cities().get(id).unwrap(), p))
            .unwrap();
        w.set_city_worked_plots(id, vec![]);
        reassign_citizens(&mut w, id);
        assert_eq!(w.cities().get(id).unwrap().worked_plots, first);
        assert!(std::sync::Arc::ptr_eq(
            w.state().derived().assignments[id.index()]
                .as_ref()
                .unwrap(),
            &saved
        ));
        lock(&mut w, id, other, 1);
        assert_eq!(w.cities().get(id).unwrap().worked_plots, [other]);

        // Even an unworked job participates in the next full assignment.
        assert!(w.state().derived().assignments[id.index()].is_some());
        w.set_terrain(first[0], c6_rules::Terrain::Mountain, false);
        assert!(w.state().derived().assignments[id.index()].is_none());
        reassign_citizens(&mut w, id);
        assert_eq!(w.cities().get(id).unwrap().worked_plots, [other]);
    }

    #[test]
    fn assignment_prefers_the_first_bundle_that_meets_food_then_compares_yield_scores() {
        let mask = CitizenFocus::default();
        let score = |food, production, gold| {
            Score::new(Yields::whole(food, production, gold, 0, 0, 0), mask)
        };
        let slots = [
            (PlotId::new(1), score(0, 4, 0)),
            (PlotId::new(2), score(0, 0, 8)),
            (PlotId::new(3), score(1, 0, 0)),
            (PlotId::new(4), score(2, 0, 0)),
        ];
        // The best individual job at capacity one produces no food.
        // Its pair with the final job meets two food, but misses three.
        for (needed, expected) in [(0, [2, 1]), (2, [4, 1]), (3, [2, 1])] {
            let mut worked = Vec::new();
            allocate(&mut worked, &slots, 2, needed);
            assert_eq!(worked, expected.map(PlotId::new));
        }
        let mut tie = Vec::new();
        allocate(&mut tie, &slots, 1, 0);
        assert_eq!(tie, [PlotId::new(1)]);
    }
}
