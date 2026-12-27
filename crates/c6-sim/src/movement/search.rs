//! Turn-aware A* and bounded tactical reach on the same directed edges.
use super::{
    NavView,
    frontier::{Bound, Frontiers, borders_fog},
    navigation::Navigation,
    profile::UnitMoveProfile,
    queue::{Dial, Heap},
};
use crate::SimRuntime;
use c6_core::{HexGeometry, MovementPoints as Mp, PlotId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{GameState, Unit};

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub plot: PlotId,
    /// Zero is the current activation, one is the next activation.
    pub turn: u32,
    pub remaining: Mp,
    pub exit_cost: Mp,
    pub embarked: bool,
    pub tunnel: bool,
    pub can_stop: bool,
    /// Independent balance of the land members while a ship accompanies them.
    pub land_remaining: Option<Mp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Label {
    at: Arrival,
    parent: u32,
    prior: u32,
    stale: bool,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct PathScratch {
    pub(super) generation: u32,
    pub(super) exhausted: Option<UnitId>,
    heads: Vec<(u32, u32)>,
    emitted: Vec<u32>,
    labels: Vec<Label>,
    heap: Heap,
    dial: Dial,
    stride: usize,
    pub(super) results: Vec<Arrival>,
    positions: Vec<u32>,
}
impl PathScratch {
    fn reset(&mut self, n: usize, bound: Option<u32>, maximum: Mp) {
        self.exhausted = None;
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.heads.fill((0, 0));
            self.emitted.fill(0);
            self.generation = 1;
        }
        self.heads.resize(n * 2, (0, 0));
        self.emitted.resize(n, 0);
        self.positions.resize(n, 0);
        self.labels.clear();
        self.results.clear();
        self.heap.clear();
        // Very large custom MP pools use the heap instead of a huge sparse array.
        self.stride = 0;
        if let Some(turns) = bound
            && maximum.q8() <= 16384
        {
            self.stride = maximum.q8() as usize + 1;
            self.dial.reset(self.stride * turns as usize);
        }
    }
    /// After exhausting an unbounded search all reachable stops have a
    /// label. A present label may still be transit-only.
    pub(super) fn ruled_out(&self, unit: UnitId, goal: PlotId) -> bool {
        if self.exhausted != Some(unit) {
            return false;
        }
        if goal.index() >= self.heads.len() / 2 {
            return true;
        }
        let i = goal.index() * 2;
        self.heads[i..i + 2]
            .iter()
            .all(|&(stamp, _)| stamp != self.generation)
    }

    pub(super) fn arrival_index(&self, p: PlotId) -> Option<usize> {
        let i = p.index();
        (*self.emitted.get(i)? == self.generation).then(|| self.positions[i] as usize)
    }
    pub(super) fn arrival(&self, p: PlotId) -> Option<Arrival> {
        Some(self.results[self.arrival_index(p)?])
    }
    /// Transit labels are normally omitted from reach results. A tactical
    /// assignment can depend on a friendly unit vacating this plot first.
    pub(super) fn transit(&self, plot: PlotId) -> Option<Arrival> {
        let mut best: Option<Arrival> = None;
        for &(stamp, mut i) in &self.heads[plot.index() * 2..plot.index() * 2 + 2] {
            if stamp != self.generation {
                continue;
            }
            while i != NONE {
                let l = self.labels[i as usize];
                let a = l.at;
                if !l.stale
                    && !a.can_stop
                    && best.is_none_or(|b| {
                        a.turn < b.turn || a.turn == b.turn && a.remaining > b.remaining
                    })
                {
                    best = Some(a);
                }
                i = l.prior;
            }
        }
        best
    }
    #[inline(always)]
    fn pop(&mut self) -> Option<u32> {
        if self.stride != 0 {
            self.dial.pop()
        } else {
            self.heap.pop()
        }
    }

    #[inline(always)]
    fn insert<const SOLO: bool>(&mut self, q: &Query<'_>, at: Arrival, parent: u32) {
        let slot = &mut self.heads[at.plot.index() * 2 + at.embarked as usize];
        let prior = if slot.0 == self.generation {
            slot.1
        } else {
            NONE
        };
        let mut cur = prior;
        // An earlier legal stop can wait and depart with its local allowance.
        // A transit-only stack cannot. Keep incomparable labels, including
        // different exit charges, until their continuations are dominated.
        while cur != NONE {
            let old = &mut self.labels[cur as usize];
            if !old.stale {
                if q.dominates::<SOLO>(old.at, at) {
                    return;
                }
                if q.dominates::<SOLO>(at, old.at) {
                    old.stale = true;
                }
            }
            cur = old.prior;
        }
        let id = self.labels.len() as u32;
        *slot = (self.generation, id);
        self.labels.push(Label {
            at,
            parent,
            prior,
            stale: false,
        });
        if self.stride != 0 {
            self.dial.push(
                (at.turn as usize + 1) * self.stride - 1 - at.remaining.q8() as usize,
                id,
            );
        } else {
            let key = q.priority(at);
            self.heap.push(key, id);
        }
    }

    /// Reuse the exact parent chain that produced a tactical stop. Materializing
    /// a path replaces the result buffer, consuming the reach query.
    fn stop_label(&self, goal: PlotId) -> Option<u32> {
        let at = self.arrival(goal)?;
        let mut id = self.heads[goal.index() * 2 + at.embarked as usize].1;
        while id != NONE {
            let label = self.labels[id as usize];
            if label.at == at {
                return Some(id);
            }
            id = label.prior;
        }
        None
    }

    pub(super) fn parent_plot(&self, goal: PlotId) -> Option<PlotId> {
        let parent = self.labels[self.stop_label(goal)? as usize].parent;
        (parent != NONE).then(|| self.labels[parent as usize].at.plot)
    }

    pub(super) fn path_to_stop(&mut self, goal: PlotId) -> bool {
        let Some(id) = self.stop_label(goal) else {
            return false;
        };
        self.path(id);
        true
    }

    pub(super) fn can_begin_path(&self, goal: PlotId) -> bool {
        let Some(mut id) = self.stop_label(goal) else {
            return false;
        };
        while self.labels[id as usize].parent != NONE {
            let label = self.labels[id as usize];
            if label.at.turn == 0 && label.at.can_stop {
                return true;
            }
            id = label.parent;
        }
        false
    }

    fn path(&mut self, mut id: u32) {
        self.results.clear();
        while self.labels[id as usize].parent != NONE {
            let label = self.labels[id as usize];
            self.results.push(label.at);
            id = label.parent;
        }
        self.results.reverse();
    }
}

pub(super) enum Target<'a> {
    Reach(u32),
    /// One activation, restricted to stops that leave movement for an attack.
    AttackReach,
    Plot(PlotId),
    Restricted(PlotId, &'a [u16], bool),
    /// Validate a proposed suffix against a geometric hop lower bound.
    Candidate(PlotId, &'a [PlotId]),
    Frontier(&'a mut Frontiers),
    #[cfg(test)]
    ExhaustiveFrontier,
}

struct Query<'a> {
    avoid: Option<(&'a [u16], bool)>,
    field: Option<Bound<'a>>,
    nav: &'a Navigation,
    geom: &'a HexGeometry,
    commanders: Vec<(usize, Option<PlotId>, u32)>,
    profile: UnitMoveProfile,
    landing: Option<Box<(UnitMoveProfile, [usize; super::profile::CAPACITY])>>,
    goal: Option<PlotId>,
    bound: Option<u32>,
    max_mp: u32,
    min_edge: u32,
    fresh: bool,
    pack_tie: bool,
    attack_reach: bool,
}

impl Query<'_> {
    #[inline]
    fn water<const SOLO: bool>(&self, p: PlotId, embarked: bool) -> bool {
        embarked || !SOLO && self.profile.naval_lead() && self.nav.embarked(p)
    }
    fn refill<const SOLO: bool>(&self, a: Arrival) -> Mp {
        self.allowance::<SOLO>(
            a.plot,
            self.water::<SOLO>(a.plot, a.embarked),
            a.land_remaining.is_none(),
        )
    }
    #[inline]
    fn allowance<const SOLO: bool>(&self, plot: PlotId, water: bool, detached: bool) -> Mp {
        if SOLO {
            return self.profile.lead_allowance(self.nav.territory(plot), water);
        }
        let mut led = [false; super::profile::CAPACITY];
        for &(index, source, radius) in &self.commanders {
            led[index] |= source.is_none_or(|p| self.geom.distance(p, plot) <= radius);
        }
        if detached && let Some((land, i)) = self.landing.as_deref() {
            let led = i.map(|k| led[k]);
            return land.commanded(self.nav.territory(plot), water, led);
        }
        self.profile.commanded(self.nav.territory(plot), water, led)
    }

    #[inline]
    fn dominates<const SOLO: bool>(&self, a: Arrival, b: Arrival) -> bool {
        if !SOLO
            && (a.land_remaining.is_some() != b.land_remaining.is_some()
                || a.land_remaining < b.land_remaining)
            || a.turn > b.turn
        {
            return false;
        }
        if a.turn < b.turn && a.can_stop && self.refill::<SOLO>(a) >= b.remaining {
            return true;
        }
        a.remaining >= b.remaining && a.exit_cost <= b.exit_cost
    }

    fn priority(&self, a: Arrival) -> u64 {
        // Optimistically spend the distance lower bound using the largest
        // possible future refill. A fresh minimum move still spends >= min_edge.
        let distance = match self.field {
            Some(field) => field.quarters(a.plot),
            None => self.goal.map_or(0, |g| self.geom.distance(a.plot, g)),
        };
        self.key(a, distance)
    }

    fn key(&self, a: Arrival, distance: u32) -> u64 {
        let h = if self.field.is_some() {
            Mp::from_quarters(distance).q8()
        } else {
            distance.saturating_mul(self.min_edge)
        };
        let left = a.remaining.q8();
        let (turn, remaining) = if h <= left {
            (a.turn, left - h)
        } else {
            let need = h - left;
            let turns = need.div_ceil(self.max_mp);
            (
                a.turn.saturating_add(turns),
                turns.wrapping_mul(self.max_mp).wrapping_sub(need),
            )
        };
        // At equal total estimate, larger h means smaller known cost.
        // Preserve all 32 Q8 bits for oversized custom movement pools.
        if self.pack_tie {
            let known_order = if self.min_edge == 0 {
                0
            } else {
                !(distance.min(u16::MAX as u32) as u16)
            };
            ((turn as u64) << 32) | (((!remaining as u16) as u64) << 16) | known_order as u64
        } else {
            ((turn as u64) << 32) | (!remaining as u64)
        }
    }

    #[inline(always)]
    fn expand<const SINGLE: bool, const SOLO: bool>(
        &self,
        s: &mut PathScratch,
        id: u32,
        label: Label,
        to: PlotId,
        dir: usize,
    ) {
        let a = label.at;
        if label.parent != NONE && self.nav.tile(a.plot).no_transit() {
            return;
        }
        // Formation movement checks the *parent's* turn. This includes
        // the edge out of a first-turn stop that requires a refill.
        if a.turn == 0
            && self.avoid.is_some_and(|(levels, water_only)| {
                levels[to.index()] != 0 && (!water_only || self.nav.tile(to).water())
            })
        {
            return;
        }
        // Every arrival has a fixed surface on this tile. Skip backward
        // edges before decoding terrain if even a minimum step cannot improve
        // the existing exit-free arrival, now or after a refill.
        if (SOLO || self.landing.is_none())
            && SINGLE
            && s.arrival(to).is_some_and(|a| a.exit_cost.is_zero())
        {
            return;
        }
        let slot = s.heads[to.index() * 2
            + (self.profile.lead.domain == c6_rules::Domain::Land && self.nav.embarked(to))
                as usize];
        if (SOLO || self.landing.is_none()) && slot.0 == s.generation {
            let best = s.labels[slot.1 as usize].at;
            let cheapest = Mp::from_q8(self.min_edge);
            if best.turn <= a.turn
                && best.exit_cost.is_zero()
                && best.remaining >= a.remaining - cheapest
                && (SINGLE
                    || best.can_stop
                        && self.refill::<SOLO>(best) >= self.refill::<SOLO>(a) - cheapest)
            {
                return;
            }
        }
        let tunnel = dir == 6;
        let split = !SOLO && a.land_remaining.is_some() && self.nav.leaves_ship(to);
        if !SOLO && tunnel && a.land_remaining.is_some()
            || split && self.attack_reach && self.profile.naval_lead()
        {
            return;
        }
        let detached = SOLO || a.land_remaining.is_none() || split;
        let active = if !SOLO && detached {
            self.landing.as_deref().map_or(&self.profile, |v| &v.0)
        } else {
            &self.profile
        };
        if split
            && !a.can_stop
            && self
                .nav
                .occupied(self.profile.formations & !active.formations, a.plot)
        {
            return;
        }
        let embarked = if split {
            self.nav.embarked(a.plot)
        } else {
            a.embarked
        };
        let can_stop = !self.nav.conflict(active, to);
        if !can_stop && self.goal == Some(to) {
            return;
        }
        let Some(step) = self.nav.step::<SOLO>(active, a.plot, to, dir, embarked) else {
            return;
        };
        let full = label.parent == NONE && self.fresh;
        let cost = step.cost + a.exit_cost;
        let available = if split {
            a.land_remaining.unwrap()
        } else {
            a.remaining
        };
        let now = !a.remaining.is_zero()
            && !available.is_zero()
            && (available >= cost || full && !tunnel);
        let arrive = |turn: u32, mp: Mp, cost: Mp| {
            let remaining = if step.triggers_zoc {
                Mp::ZERO
            } else {
                mp - cost
            };
            let exit_cost = if !remaining.is_zero()
                && self.water::<SOLO>(a.plot, a.embarked)
                    != self.water::<SOLO>(to, step.next_embarked)
            {
                mp - self.allowance::<SOLO>(
                    a.plot,
                    self.water::<SOLO>(to, step.next_embarked),
                    detached,
                )
            } else {
                Mp::ZERO
            };
            Arrival {
                plot: to,
                turn,
                remaining,
                exit_cost,
                embarked: step.next_embarked,
                tunnel,
                can_stop,
                land_remaining: if detached {
                    None
                } else {
                    let land = if turn == a.turn {
                        a.land_remaining.unwrap()
                    } else {
                        self.allowance::<SOLO>(a.plot, self.water::<SOLO>(a.plot, a.embarked), true)
                    };
                    Some(if step.triggers_zoc {
                        Mp::ZERO
                    } else {
                        land - cost
                    })
                },
            }
        };
        if now {
            let next = arrive(a.turn, available, cost);
            // A forced stop or a last-MP arrival cannot fire or continue.
            if SINGLE && self.attack_reach && next.remaining.is_zero() {
                return;
            }
            if can_stop || next.remaining > next.exit_cost {
                s.insert::<SOLO>(self, next, id);
            }
        }
        if SINGLE || !a.can_stop || self.bound.is_some_and(|n| a.turn + 1 >= n) {
            return;
        }
        let refill = if split {
            self.allowance::<SOLO>(a.plot, embarked, true)
        } else {
            self.refill::<SOLO>(a)
        };
        if refill.is_zero() || tunnel && refill < step.cost {
            return;
        }
        // A voluntary wait can be essential before a friendly stack, or if
        // crossing to a slower domain would otherwise waste a larger refill.
        if now
            && can_stop
            && refill - step.cost
                <= self.allowance::<SOLO>(to, self.water::<SOLO>(to, step.next_embarked), detached)
        {
            return;
        }
        let next = arrive(a.turn + 1, refill, step.cost);
        if can_stop || next.remaining > next.exit_cost {
            s.insert::<SOLO>(self, next, id);
        }
    }
}

pub(super) fn commanders<'a>(
    r: &'a CompiledRules,
    state: &'a GameState,
    u: &'a Unit,
    view: NavView,
) -> impl Iterator<Item = (usize, Option<PlotId>, u32)> + 'a {
    std::iter::once(u)
        .chain(
            state
                .escort_group(u.id)
                .others(u.id)
                .filter_map(move |id| state.units().get(id)),
        )
        .enumerate()
        .flat_map(move |(index, m)| {
            crate::progression::great_people::military::commanders(r, state, m)
                .map(move |source| (index, source, 2))
                .chain(
                    crate::progression::religion::guru::sources(r, state, m)
                        .filter(move |source| {
                            source.is_none_or(|p| {
                                view.observer().is_none_or(|viewer| {
                                    state
                                        .players()
                                        .get(viewer)
                                        .is_some_and(|player| player.visible.contains(p.index()))
                                })
                            })
                        })
                        .map(move |source| (index, source, 1)),
                )
        })
}

pub(super) fn run<const SINGLE: bool>(
    r: &CompiledRules,
    state: &GameState,
    nav: &mut Navigation,
    s: &mut PathScratch,
    u: &Unit,
    view: NavView,
    target: Target<'_>,
    limit: usize,
) -> bool {
    let mut avoid = None;
    let attack_reach = matches!(target, Target::AttackReach);
    let mut candidate = None;
    let (goal, bound, fields) = match target {
        Target::Candidate(goal, path) => {
            candidate = Some(path);
            (Some(goal), None, None)
        }
        Target::Restricted(p, levels, water_only) => {
            if levels.len() != state.board().plot_count() {
                return false;
            }
            avoid = Some((levels, water_only));
            (Some(p), None, None)
        }
        Target::Plot(p) => (Some(p), None, None),
        Target::AttackReach => (None, Some(1), None),
        Target::Reach(n) => (None, Some(n), None),
        Target::Frontier(f) => (None, None, Some(f)),
        #[cfg(test)]
        Target::ExhaustiveFrontier => (None, None, None),
    };
    let start = u.plot;
    let geom = state.board().geometry();
    if goal.is_some_and(|g| g.index() >= geom.plot_count()) {
        return false;
    }
    let Some(profile) = UnitMoveProfile::new(r, state, u) else {
        return false;
    };
    let landing = profile.without_ships().map(Box::new);
    let land_remaining = super::escorts::landing(r, state, u).map(|v| v.movement);
    if nav.prepare(r, state, u.owner, view).is_none() {
        return false;
    }
    if let Some(g) = goal
        && landing.is_none()
        && g != start
        && (!nav.connected(geom, &profile, start, g) || nav.conflict(&profile, g))
    {
        return false;
    }
    let Ok(cursor) = super::formation_cursor(r, state, *u) else {
        return false;
    };
    let remaining = cursor.movement;
    let fresh = !cursor.has_moved && remaining == cursor.movement_start;
    let commanders: Vec<_> = commanders(r, state, u, view).collect();
    let maximum = profile
        .maximum()
        .max(landing.as_deref().map_or(Mp::ZERO, |v| v.0.maximum()))
        .add_signed_whole(i32::from(!commanders.is_empty()));
    let mut min_edge = nav.minimum(&profile, start);
    if let Some((land, _)) = landing.as_deref() {
        min_edge = min_edge.min(nav.minimum(land, start));
    }
    if fresh && !remaining.is_zero() {
        min_edge = min_edge.min(remaining.q8());
    }
    let frontier = if goal.is_none() && bound.is_none() {
        state.players().get(u.owner).map(|p| &p.discovered)
    } else {
        None
    };
    let field = match (fields, frontier) {
        (Some(fields), Some(seen))
            if landing.is_none()
                && !nav.has_portals()
                && !borders_fog(geom, seen, start)
                && nav.passable(&profile, start) =>
        {
            // A full turn always buys at least one ordinary step. Cap the
            // lower bound at the smallest possible fresh budget, including
            // territory changes and the actual first-turn allowance.
            let mut cap = profile
                .allowance(0, false)
                .min(profile.allowance(1, false).min(profile.allowance(2, false)));
            if profile.lead.can_embark || profile.naval_lead() {
                cap = cap
                    .min(profile.allowance(0, true))
                    .min(profile.allowance(1, true).min(profile.allowance(2, true)));
            }
            if fresh && !remaining.is_zero() {
                cap = cap.min(remaining);
            }
            // A same-surface step without a river costs at most three MP.
            let cap = cap.min(Mp::from_whole(3)).quarters();
            if fields.boundary(geom, seen).is_none() {
                return false;
            }
            let Some(field) = fields.distances(geom, nav, &profile, start, cap) else {
                return false;
            };
            Some(field)
        }
        _ => None,
    };
    let q = Query {
        avoid,
        landing,
        commanders,
        nav,
        field,
        geom,
        profile,
        goal,
        bound,
        max_mp: maximum.q8().max(1),
        min_edge,
        attack_reach,
        pack_tie: maximum.max(remaining).q8() <= u16::MAX as u32,
        fresh,
    };
    let origin = Arrival {
        plot: start,
        turn: 0,
        remaining,
        exit_cost: cursor.exit_cost,
        embarked: u.embarked,
        tunnel: false,
        can_stop: true,
        land_remaining,
    };
    let capacity = maximum
        .max(remaining)
        .max(land_remaining.unwrap_or(Mp::ZERO));
    if candidate.is_some() && (nav.has_portals() || q.min_edge == 0) {
        return false;
    }
    // The validated path is optimal if it attains the relaxed lower bound.
    // Packed priorities include a tie field, not part of the arrival cost.
    if (field.is_some() || candidate.is_some())
        && let Some(id) = follow_candidate(&q, s, origin, capacity, candidate)
    {
        let end = s.labels[id as usize].at;
        let shift = if q.pack_tie { 16 } else { 0 };
        if q.key(end, 0) >> shift == q.priority(origin) >> shift {
            s.path(id);
            return true;
        }
    }
    if candidate.is_some() {
        return false;
    }
    // A single A* pass breaks ties deterministically by known cost and
    // insertion order. Tactical reach still uses its bounded Dial queue.
    // Choose once, outside the search loop. An unescorted unit without a
    // commander has no split balance and its terrain allowances are final.
    let found = if q.profile.escort[0].is_none() && q.commanders.is_empty() {
        walk::<SINGLE, true>(&q, s, origin, capacity, frontier, limit)
    } else {
        walk::<SINGLE, false>(&q, s, origin, capacity, frontier, limit)
    };
    if !found && avoid.is_none() && goal.is_some() && limit == usize::MAX {
        s.exhausted = Some(u.id);
    }
    found
}

fn follow_candidate(
    q: &Query<'_>,
    s: &mut PathScratch,
    origin: Arrival,
    capacity: Mp,
    hint: Option<&[PlotId]>,
) -> Option<u32> {
    s.reset(q.geom.plot_count(), None, capacity);
    s.insert::<false>(q, origin, NONE);
    let mut id = 0;
    let mut steps = hint.unwrap_or_default().iter();
    loop {
        let label = s.labels[id as usize];
        let p = label.at.plot;
        let neighbors = q.geom.neighbors_raw(p);
        let dir = if let Some(field) = q.field {
            let Some(dir) = field.successor(p) else {
                return (label.at.can_stop && field.goal(p)).then_some(id);
            };
            dir
        } else {
            let Some(&to) = steps.next() else {
                return (label.at.can_stop && q.goal == Some(p)).then_some(id);
            };
            if to.is_none() {
                return None;
            }
            neighbors.iter().position(|&n| n == to)?
        };
        let to = neighbors[dir];
        let next = s.labels.len();
        q.expand::<false, false>(s, id, label, to, dir);
        if next == s.labels.len() {
            return None;
        }
        id = next as u32;
    }
}

fn walk<const SINGLE: bool, const SOLO: bool>(
    q: &Query<'_>,
    s: &mut PathScratch,
    origin: Arrival,
    capacity: Mp,
    frontier: Option<&c6_core::BitSet>,
    limit: usize,
) -> bool {
    let (nav, geom, bound, goal, start) = (q.nav, q.geom, q.bound, q.goal, origin.plot);
    s.reset(geom.plot_count(), bound, capacity);
    s.insert::<SOLO>(q, origin, NONE);
    let mut expanded = 0usize;
    while let Some(id) = s.pop() {
        let label = s.labels[id as usize];
        if label.stale {
            continue;
        }
        let a = label.at;
        if goal == Some(a.plot)
            || a.can_stop
                && frontier.is_some_and(|seen| {
                    q.field
                        .map_or_else(|| borders_fog(geom, seen, a.plot), |f| f.goal(a.plot))
                })
        {
            s.path(id);
            return true;
        }
        if bound.is_some()
            && a.can_stop
            && a.plot != start
            && s.emitted[a.plot.index()] != s.generation
        {
            s.positions[a.plot.index()] = s.results.len() as u32;
            s.results.push(a);
            s.emitted[a.plot.index()] = s.generation;
        }
        if a.remaining.is_zero() && (SINGLE || bound.is_some_and(|n| a.turn + 1 >= n)) {
            continue;
        }
        if SINGLE && q.attack_reach && a.remaining <= Mp::from_q8(q.min_edge) + a.exit_cost {
            continue;
        }
        if expanded >= limit {
            return false;
        }
        expanded += 1;
        for (dir, to) in geom
            .neighbors_raw(a.plot)
            .into_iter()
            .enumerate()
            .chain(nav.portals(a.plot).iter().map(|&to| (6, to)))
        {
            if to.is_some() && to != start {
                q.expand::<SINGLE, SOLO>(s, id, label, to, dir);
            }
        }
    }
    bound.is_some()
}

/// Earliest legal stops within one or two activations, excluding the origin.
/// The returned slice reuses runtime storage and lives until the next search.
pub fn tactical_reach<'a>(
    r: &CompiledRules,
    state: &GameState,
    rt: &'a mut SimRuntime,
    unit: UnitId,
    view: NavView,
    turns: u8,
) -> &'a [Arrival] {
    let Some(u) = state.units().get(unit) else {
        return &[];
    };
    let success = match turns {
        1 => run::<true>(
            r,
            state,
            &mut rt.nav,
            &mut rt.scratch.paths,
            u,
            view,
            Target::Reach(1),
            usize::MAX,
        ),
        2 => run::<false>(
            r,
            state,
            &mut rt.nav,
            &mut rt.scratch.paths,
            u,
            view,
            Target::Reach(2),
            usize::MAX,
        ),
        _ => false,
    };
    if !success {
        return &[];
    }
    &rt.scratch.paths.results
}

pub fn reachable_plots(
    r: &CompiledRules,
    state: &GameState,
    rt: &mut SimRuntime,
    unit: UnitId,
) -> Vec<(PlotId, Mp)> {
    tactical_reach(r, state, rt, unit, NavView::Actual, 1)
        .iter()
        .map(|a| (a.plot, a.remaining))
        .collect()
}

/// Includes transit-only steps and turn boundaries for validated execution.
pub fn route<'a>(
    r: &CompiledRules,
    state: &GameState,
    rt: &'a mut SimRuntime,
    unit: UnitId,
    goal: PlotId,
    view: NavView,
    max_expansions: usize,
) -> Option<&'a [Arrival]> {
    run::<false>(
        r,
        state,
        &mut rt.nav,
        &mut rt.scratch.paths,
        state.units().get(unit)?,
        view,
        Target::Plot(goal),
        max_expansions,
    )
    .then_some(&rt.scratch.paths.results)
}

pub fn find_path(
    r: &CompiledRules,
    state: &GameState,
    rt: &mut SimRuntime,
    unit: UnitId,
    goal: PlotId,
    discovered_only: bool,
    max_expansions: usize,
) -> Option<Vec<PlotId>> {
    let view = if discovered_only {
        NavView::Observed(state.units().get(unit)?.owner)
    } else {
        NavView::Actual
    };
    Some(
        route(r, state, rt, unit, goal, view, max_expansions)?
            .iter()
            .map(|a| a.plot)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapProfile, MatchConfig, Simulator};
    use c6_core::{EntityId, PlayerId, RouteTier};
    use c6_state::DeltaLog;

    #[test]
    fn attack_reach_equals_full_reach_filtered_after_search() {
        let (rules, ids) = c6_rules::stock_rules();
        let actor = PlayerId::new(0);
        let mut paths = PathScratch::default();
        for seed in 1..=12 {
            let mut state = Simulator::new_stock(MatchConfig {
                map_seed: seed,
                profile: MapProfile::Custom {
                    width: 24,
                    height: 16,
                    wrap_x: seed % 2 == 0,
                },
                ..Default::default()
            })
            .snapshot();
            let id = state.players().get(actor).unwrap().units[1];
            let start = state.units().get(id).unwrap().plot;
            let mut log = DeltaLog::new();
            let mut w = state.world_mut(&mut log);
            if seed % 3 == 0 {
                for i in 0..w.state().board().plot_count() {
                    w.set_route(PlotId::from_index(i), RouteTier::Railroad);
                }
            }
            w.player_mut(actor)
                .unwrap()
                .insert_tech(rules.embark_tech.unwrap());
            let nearby: Vec<_> = w
                .state()
                .board()
                .geometry()
                .in_radius(start, 6)
                .map(|(p, _)| p)
                .collect();
            w.update_player_sight(actor, |p, _, _| {
                for plot in &nearby {
                    p.visible.insert(plot.index());
                    p.discovered.insert(plot.index());
                }
            });
            let mut nav = Navigation::default();
            for (mp, exit) in [(256, 0), (257, 0), (512, 0), (768, 32), (1024, 256)] {
                w.edit_unit(id, |u| {
                    u.kind = ids.scout;
                    u.movement = Mp::from_q8(mp);
                    u.movement_start = Mp::from_q8(768);
                    u.exit_cost = Mp::from_q8(exit);
                });
                let s = w.state();
                let unit = s.units().get(id).unwrap();
                let mut collect = |target| {
                    assert!(run::<true>(
                        rules,
                        s,
                        &mut nav,
                        &mut paths,
                        unit,
                        NavView::Observed(actor),
                        target,
                        usize::MAX
                    ));
                    paths.results.clone()
                };
                let mut expected = collect(Target::Reach(1));
                expected.retain(|a| !a.remaining.is_zero());
                assert_eq!(
                    collect(Target::AttackReach),
                    expected,
                    "seed {seed}, mp {mp}, exit {exit}"
                );
            }
        }
    }
}

#[cfg(test)]
mod equivalence;
