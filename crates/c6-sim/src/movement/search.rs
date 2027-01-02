//! Turn-aware A* and bounded tactical reach on the same directed edges.
use super::{
    NavView,
    frontier::{Bound, Frontiers, borders_fog},
    navigation::{Nav, Navigation},
    profile::{Edge, TileNav, UnitMoveProfile},
    queue::{Dial, Heap},
};
use crate::SimRuntime;
use crate::state::{GameState, Unit};
use c6_core::{EntityId, HexGeometry, MovementPoints as Mp, PlotId, UnitId};

// Placement uses CAN_SEE_PLOT | CAN_BE_NON_COMBAT (0x108). Even a
// concealed embarked Builder blocks another embarked unit (56, 1456184).
pub(super) fn embarked_defender(s: &GameState, mover: &Unit, to: PlotId) -> bool {
    s.has_any_unit(to)
        && s.units_at(to).any(|id| {
            s.units().get(id).is_some_and(|u| {
                u.owner != mover.owner
                    && u.embarked
                    && s.rules().unit(u.kind).layer_mask()
                        == s.rules().unit(mover.kind).layer_mask()
            })
        })
}

mod ordered;
mod projection;
use projection::Projection;

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub plot: PlotId,
    /// Zero is the current activation, one is the next activation.
    pub turn: u32,
    pub remaining: Mp,
    /// Individual action budget of the queried unit, absent if it stayed behind.
    pub unit_remaining: Option<Mp>,
    /// Added to the next edge of this path only. Never stored on a unit.
    pub exit_cost: Mp,
    pub embarked: bool,
    pub tunnel: bool,
    pub can_stop: bool,
    /// Independent balance of the land members while a ship accompanies them.
    pub land_remaining: Option<Mp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Label {
    // PathCost for military influence, step count for other searches.
    rank: u32,
    at: Arrival,
    parent: u32,
    prior: u32,
    stale: bool,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct PathScratch {
    pub(super) generation: u32,
    pub(super) exhausted: Option<UnitId>,
    // A failed flood cannot exclude other goals if a different destination
    // row or column could admit one of the skipped entries.
    skipped_hazard: bool,
    heads: Vec<(u32, u32)>,
    emitted: Vec<u32>,
    labels: Vec<Label>,
    heap: Heap,
    dial: Dial,
    stride: usize,
    pub(crate) results: Vec<Arrival>,
    positions: Vec<u32>,
    ordered: ordered::Queue,
    connectivity: Connectivity,
    pub(super) visits: Vec<Visit>,
}
/// A planning child notification, before any decrease-key or rejection.
#[derive(Clone, Copy, Debug)]
pub(super) struct Visit {
    pub at: Arrival,
    pub parent: PlotId,
    pub first: bool,
    pub defended: bool,
}
impl PathScratch {
    fn reset(&mut self, n: usize, bound: Option<u32>, maximum: Mp) {
        self.exhausted = None;
        self.skipped_hazard = false;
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
    fn pop(&mut self, q: &Query<'_>) -> Option<u32> {
        if q.military_influence.is_some() {
            self.ordered.open.pop().map(|(_, id)| id)
        } else if self.stride != 0 {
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
        if let Some(mode) = q.military_influence {
            // PlotsOnly keeps one node per plot. Routes with equal PathCost
            // can have different movement left, so use XP2 open-list ties.
            let rank = if parent == NONE {
                0
            } else {
                let from = self.labels[parent as usize];
                let cost = from.at.remaining - at.remaining;
                from.rank
                    .saturating_add(ordered::edge_score(q, &mode, at, cost))
            };
            let open = &mut self.ordered.open;
            let label = Label {
                rank,
                at,
                parent,
                prior: NONE,
                stale: false,
            };
            if prior != NONE {
                if self.labels[prior as usize].rank > rank {
                    self.labels[prior as usize] = label;
                    if let Some(i) = open.iter().position(|&(_, n)| n == prior) {
                        open[i].0 = rank;
                        super::queue::decrease(open, i, rank, |entry| entry.0);
                    }
                }
            } else {
                let id = self.labels.len() as u32;
                *slot = (self.generation, id);
                let i = super::queue::insertion(open, (rank, rank), |entry| entry.0);
                open.insert(i, (rank, id));
                self.labels.push(label);
            }
            return;
        }
        let steps = if parent == NONE {
            0
        } else {
            self.labels[parent as usize].rank + 1
        };
        let mut cur = prior;
        // An earlier legal stop can wait and depart with its local allowance.
        // A transit-only stack cannot. Keep incomparable labels, including
        // different exit charges, until their continuations are dominated.
        while cur != NONE {
            let old = &mut self.labels[cur as usize];
            if !old.stale {
                let tied =
                    self.stride != 0 && old.at.turn == at.turn && old.at.remaining == at.remaining;
                if (!tied || old.rank <= steps) && q.dominates::<SOLO>(old.at, at) {
                    return;
                }
                if (!tied || steps <= old.rank) && q.dominates::<SOLO>(at, old.at) {
                    old.stale = true;
                }
            }
            cur = old.prior;
        }
        let id = self.labels.len() as u32;
        *slot = (self.generation, id);
        self.labels.push(Label {
            rank: steps,
            at,
            parent,
            prior,
            stale: false,
        });
        if self.stride != 0 {
            self.dial.push(
                (at.turn as usize + 1) * self.stride - 1 - at.remaining.q8() as usize
                    + 2 * steps as usize,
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

/// Decisions shared by order execution, route previews and the weighted search.
/// The search borrows the observer's masks and danger field only for its duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovementPolicy<'a> {
    pub(crate) route: RoutePolicy,
    pub(crate) danger: Danger<'a>,
}

/// Decisions used during expansion. Exposure is resolved before search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoutePolicy {
    knowledge: Knowledge,
    ignore_future: bool,
    ignore_stacking: bool,
    attack: AttackPermission,
    exploration: Exploration,
    avoid_hostile: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Knowledge {
    Observed,
    FirstUnknown,
    BeyondFrontier,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exposure<'a> {
    pub(super) levels: &'a [u16],
    pub(super) water_only: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Danger<'a> {
    Avoid(Exposure<'a>),
    Ignore,
    Capture,
    Embarked,
    Influence,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttackPermission {
    None,
    Preview,
    Issued,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exploration {
    None,
    Scout,
    AvoidHostile,
    CampPatrol,
}

impl RoutePolicy {
    const MOVE: Self = Self {
        knowledge: Knowledge::BeyondFrontier,
        ignore_future: false,
        ignore_stacking: false,
        attack: AttackPermission::None,
        exploration: Exploration::None,
        avoid_hostile: false,
    };
    pub(super) const PLAN: Self = Self {
        knowledge: Knowledge::Observed,
        ..Self::MOVE
    };
    pub(super) const PATROL: Self = Self {
        exploration: Exploration::CampPatrol,
        ..Self::PLAN
    };
    pub(super) const SCOUT: Self = Self {
        exploration: Exploration::Scout,
        ..Self::PLAN
    };

    pub(crate) fn ordinary(self) -> bool {
        self.knowledge == Knowledge::BeyondFrontier
            && !self.ignore_future
            && !self.ignore_stacking
            && self.attack == AttackPermission::None
            && self.exploration == Exploration::None
    }
    pub(crate) fn attacking(self) -> bool {
        self.attack == AttackPermission::Issued
    }
    pub(crate) fn automated_exploration(self) -> bool {
        self.exploration == Exploration::AvoidHostile && self.ignore_future
    }
    pub(crate) fn known_only(self) -> bool {
        self.knowledge == Knowledge::FirstUnknown || self.exploration == Exploration::CampPatrol
    }
    pub(crate) fn exploring(self) -> bool {
        matches!(
            self.exploration,
            Exploration::Scout | Exploration::AvoidHostile
        )
    }
    pub(crate) fn tactical(self) -> bool {
        self.ignore_future && !self.exploring()
    }
}

impl<'a> MovementPolicy<'a> {
    /// Ordinary formation movement with the live budget.
    pub const MOVE: Self = Self {
        route: RoutePolicy::MOVE,
        danger: Danger::Ignore,
    };
    pub(super) const SWAP: Self = Self::MOVE.ignoring_stacking();

    pub(super) const fn ignoring_stacking(mut self) -> Self {
        self.route.ignore_stacking = true;
        self
    }

    pub const SAFE: Self = Self {
        danger: Danger::Capture,
        ..Self::MOVE
    };
    /// Search for a live attack order on a visible destination.
    pub const ATTACK: Self = Self {
        route: RoutePolicy {
            attack: AttackPermission::Issued,
            ..RoutePolicy::MOVE
        },
        ..Self::MOVE
    };
    /// Preview an attack into a visible destination. The last edge still needs a live attack.
    pub const PREVIEW: Self = Self {
        route: RoutePolicy {
            attack: AttackPermission::Preview,
            ..RoutePolicy::MOVE
        },
        ..Self::MOVE
    };
    pub(crate) const EXPLORE: Self = Self::explore(true, true);
    pub const fn explore(avoid_hostile: bool, ignore_future: bool) -> Self {
        Self {
            route: RoutePolicy {
                exploration: if avoid_hostile {
                    Exploration::AvoidHostile
                } else {
                    Exploration::Scout
                },
                ignore_future,
                ..RoutePolicy::MOVE
            },
            danger: Danger::Influence,
        }
    }
    /// Future turns may cross occupied stops and unexplored terrain.
    pub const PROJECTED: Self = Self::projected(false, false, false);
    /// Only the last step may enter unexplored terrain.
    pub const WORKER: Self = Self {
        route: RoutePolicy {
            avoid_hostile: true,
            ..Self::KNOWN.route
        },
        ..Self::KNOWN
    };
    pub const KNOWN: Self = Self {
        danger: Danger::Ignore,
        ..Self::projected(true, false, false)
    };
    pub const KNOWN_SAFE: Self = Self::projected(true, true, false);

    /// Reject exposed plots using the supplied per-plot danger levels.
    pub fn avoiding(self, levels: &'a [u16]) -> Self {
        Self {
            danger: Danger::Avoid(Exposure {
                levels,
                water_only: false,
            }),
            ..self
        }
    }

    /// Check exposure only while crossing water.
    pub fn avoiding_water(self, levels: &'a [u16]) -> Self {
        Self {
            danger: Danger::Avoid(Exposure {
                levels,
                water_only: true,
            }),
            ..self
        }
    }

    pub const fn projected(known: bool, capture: bool, avoid_hostile: bool) -> Self {
        Self {
            route: RoutePolicy {
                avoid_hostile,
                knowledge: if known {
                    Knowledge::FirstUnknown
                } else {
                    Knowledge::BeyondFrontier
                },
                ignore_future: true,
                ..RoutePolicy::MOVE
            },
            danger: if capture {
                Danger::Capture
            } else if known {
                Danger::Embarked
            } else {
                Danger::Ignore
            },
        }
    }
    pub(crate) fn avoids_capture(self) -> bool {
        self.danger == Danger::Capture
    }
}

pub(super) enum Target<'a> {
    Order {
        goal: Option<PlotId>,
        policy: RoutePolicy,
        avoid: Option<Exposure<'a>>,
    },
    /// Whether an ordinary order would find any path. Leaves no usable results.
    Test(PlotId),
    Ring(PlotId, u32),
    Reach(u32),
    /// Scout capture danger uses the personal movement budget through control.
    ScoutCaptureReach,
    ExplorationReach(&'a [u16]),
    /// One activation, restricted to stops that leave movement for an attack.
    AttackReach,
    /// PlotsOnly uses formation movement. Only ranged units need moves left.
    MilitaryInfluence {
        ranged: bool,
    },
    Plot(PlotId),
    Restricted(PlotId, Exposure<'a>),
    /// Validate a proposed suffix against a geometric hop lower bound.
    Candidate {
        end: PlotId,
        path: &'a [PlotId],
        frontier: bool,
    },
    Frontier(&'a mut Frontiers),
    #[cfg(test)]
    ExhaustiveFrontier,
}

impl Target<'_> {
    // Scout reach and military influence use the moving player's map.
    // The observer can see the attacker without knowing the ground behind it.
    pub(super) fn view_for(&self, u: &Unit, observer: c6_core::PlayerId) -> NavView {
        NavView::Observed(match self {
            Self::MilitaryInfluence { .. } | Self::ScoutCaptureReach => u.owner,
            _ => observer,
        })
    }
}

struct Query<'a> {
    costs: Option<&'a [[u16; 6]]>,
    hazard_sight: Option<(&'a c6_core::BitSet, Option<PlotId>)>,
    avoid_hostile: bool,
    projection: Option<Projection<'a>>,
    avoid: Option<Exposure<'a>>,
    field: Option<Bound<'a>>,
    nav: Nav<'a>,
    geom: &'a HexGeometry,
    commanders: Vec<commanders::Source>,
    pub(super) emergencies: Vec<(c6_core::PlayerId, i32)>,
    profile: UnitMoveProfile,
    landing: Option<Box<(UnitMoveProfile, [usize; super::profile::CAPACITY])>>,
    goal: Option<PlotId>,
    bound: Option<u32>,
    max_mp: u32,
    min_edge: u32,
    fresh: bool,
    landing_start: bool,
    pack_tie: bool,
    attack_reach: bool,
    military_influence: Option<Projection<'a>>,
    ranged_influence: bool,
}

pub(crate) fn off_target_axes(geom: &HexGeometry, plot: PlotId, goal: Option<PlotId>) -> bool {
    goal.is_none_or(|g| {
        let target = geom.coord(g);
        let to = geom.coord(plot);
        to.x != target.x && to.y != target.y
    })
}

impl Query<'_> {
    fn planning(&self) -> bool {
        self.bound.is_some() && self.projection.is_some()
    }

    /// Formation node validation reads danger only under current sight.
    /// The destination test compares the two map axes independently.
    #[inline]
    fn blocked_by_fire(&self, tile: TileNav, p: PlotId) -> bool {
        tile.hazardous()
            && self.hazard_sight.is_some_and(|(visible, goal)| {
                visible.contains(p.index()) && off_target_axes(self.geom, p, goal)
            })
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
        from: TileNav,
        to: PlotId,
        dir: usize,
    ) {
        let a = label.at;
        // Every arrival has a fixed surface on this tile. Skip backward
        // edges before decoding terrain if even a minimum step cannot improve
        // the existing exit-free arrival, now or after a refill.
        if (SOLO || self.landing.is_none())
            && SINGLE
            && s.arrival(to).is_some_and(|a| a.exit_cost.is_zero())
        {
            return;
        }
        // Influence can reach the first unknown plot. Movement prices
        // the actual terrain across that edge, then PathValid prevents
        // expansion from the unknown parent (Windows 53, 554459).
        let destination = if self.military_influence.is_some() {
            self.nav.beyond(to)
        } else {
            self.nav.tile(to)
        };
        let slot = s.heads[to.index() * 2
            + (self.profile.lead.domain == c6_rules::Domain::Land && !destination.land()) as usize];
        if self.military_influence.is_none()
            && (SOLO || self.landing.is_none())
            && slot.0 == s.generation
        {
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
        if self.blocked_by_fire(destination, to) {
            s.skipped_hazard = true;
            return;
        }
        let check_shore =
            !SOLO || self.profile.lead.domain == c6_rules::Domain::Land && !a.embarked;
        let mut edge = self
            .nav
            .edge_tiles(a.plot, from, destination, to, dir, check_shore);
        // PathNodeAdd calls IsValidLocation before reporting positions
        // to PlotsOnly. Its territory test reads even an unseen owner.
        if let Some(Projection {
            state, u: mover, ..
        }) = self.military_influence
            && !self.nav.explored(to)
        {
            // PathValid checks the cliff only when the child is revealed.
            // PlotsOnly still validates placement on the actual destination.
            edge.from = edge.from.without_cliffs();
            // Open borders still exclude another player's city or
            // Encampment as a firing position (Windows 53, turn 224).
            let site = self.nav.map.site(to);
            edge.owner = site.owner;
            edge.guarded = site.guarded(mover.owner, |host| state.is_at_war(mover.owner, host));
            edge.closed = !super::borders::can_enter(state, mover.owner, edge.owner);
        }
        self.traverse::<SINGLE, SOLO>(s, id, label, to, edge);
    }
}

mod commanders;
mod traverse;
use commanders::commanders;
pub(super) use commanders::supplied;
mod setup;
// A conservative, undirected relaxation of the ordered search. Both exits
// of a tunnel are linked. No costs, stacking, control or cliff direction.
#[derive(Default, Clone, Debug)]
struct Connectivity {
    seen: Vec<u8>,
    pending: [Vec<PlotId>; 2],
}
impl Connectivity {
    fn may_reach(&mut self, q: &Query<'_>, from: PlotId, goal: PlotId) -> bool {
        let mode = q.projection.unwrap();
        let open = |p: PlotId| {
            // Frontier transitions can use a different terrain assumption.
            if !mode.revealed.contains(p.index()) {
                return true;
            }
            let tile = q.nav.tile(p);
            let edge = q.nav.edge_tiles(p, tile, tile, p, 0, false);
            if mode.visible.contains(p.index()) && !mode.policy.ignore_future {
                if edge.guarded == Some(true) || edge.occupants.defender(q.profile.formations) {
                    return false;
                }
            }
            q.profile.can_enter_tile(edge)
        };
        // A landing can change the active formation halfway through the path.
        if from == goal || q.landing.is_some() {
            return true;
        }
        if !mode.can_attack() && !open(goal) {
            return false;
        }
        // The two frontiers would meet on the first expansion.
        if q.geom.is_adjacent(from, goal) {
            return true;
        }
        self.seen.clear();
        self.seen.resize(q.geom.plot_count(), 0);
        for (side, start) in [from, goal].into_iter().enumerate() {
            self.pending[side].clear();
            self.pending[side].push(start);
            self.seen[start.index()] = side as u8 + 1;
        }
        // Reject small isolated pockets cheaply. Leave larger components
        // to the ordered walk, which has to price the route anyway.
        for pop in 0..64 {
            let side = pop & 1;
            // Alternate sides, advancing one position per pair of pops.
            let Some(&p) = self.pending[side].get(pop / 2) else {
                return false;
            };
            for n in q
                .geom
                .neighbors_raw(p)
                .into_iter()
                .filter_map(PlotId::into_option)
                // The ordered walk can use live exits beyond the frontier.
                .chain(q.nav.map.exits(p).iter().copied())
            {
                let mark = &mut self.seen[n.index()];
                if *mark == 0 {
                    if !open(n) {
                        *mark = 3;
                        continue;
                    }
                    *mark = side as u8 + 1;
                    self.pending[side].push(n);
                } else if *mark == 2 - side as u8 {
                    return true;
                }
            }
        }
        true
    }
}

pub(super) use setup::Start;
pub(super) fn run<const SINGLE: bool>(
    state: &GameState,
    nav: &mut Navigation,
    s: &mut PathScratch,
    u: &Unit,
    view: NavView,
    target: Target<'_>,
    limit: usize,
    prepared: Option<&mut Start>,
) -> bool {
    let r = state.rules();
    let ring = if let Target::Ring(center, range) = target {
        Some((center, range))
    } else {
        None
    };
    let (test, target) = match target {
        Target::Ring(..) => (
            false,
            Target::Order {
                goal: None,
                policy: RoutePolicy::MOVE,
                avoid: None,
            },
        ),
        Target::Test(goal) => (
            true,
            Target::Order {
                goal: Some(goal),
                policy: RoutePolicy::MOVE,
                avoid: None,
            },
        ),
        other => (false, other),
    };
    let policy = match target {
        Target::Order { policy, .. } => Some(policy),
        _ => None,
    };
    // Order paths use the unit's exploration assumptions. Other searches
    // keep the caller's observer (notably for projected enemy movement).
    let view = match policy {
        Some(p) if p.knowledge != Knowledge::Observed => super::exploration_view(state, u),
        _ => view,
    };
    let automated = policy.is_some_and(RoutePolicy::exploring)
        || matches!(target, Target::ExplorationReach(_))
        || u.orders == crate::state::UnitOrders::active(crate::state::UnitOperation::Explore);
    let avoid = match target {
        Target::Order { avoid, .. } => avoid,
        Target::Restricted(_, exposure) => Some(exposure),
        Target::ExplorationReach(levels) => Some(Exposure {
            levels,
            water_only: false,
        }),
        _ => None,
    };
    if avoid.is_some_and(|e| e.levels.len() != state.board().plot_count()) {
        return false;
    }
    let mut projection = None;
    let avoid_hostile = matches!(target, Target::ExplorationReach(_));
    let capture_reach = matches!(target, Target::ScoutCaptureReach);
    let military_influence = matches!(target, Target::MilitaryInfluence { .. });
    let ranged_influence = matches!(target, Target::MilitaryInfluence { ranged: true });
    let attack_reach = matches!(target, Target::AttackReach);
    // A frontier hint supplies a geometric endpoint for the lower bound.
    // It does not supply a destination to the feature danger test.
    let frontier_hint = matches!(target, Target::Candidate { frontier: true, .. });
    let mut candidate = None;
    let mut current;
    let prepared = if let Some(start) = prepared {
        start
    } else {
        let start = if policy.is_some_and(|p| p.knowledge == Knowledge::Observed && !p.exploring())
        {
            Start::restored(state, u, view, None)
        } else {
            Start::new(state, u, view)
        };
        let Some(start) = start else {
            return false;
        };
        current = start;
        &mut current
    };
    let start = prepared.cursor.plot;
    let Some(player) = state.players().get(u.owner) else {
        return false;
    };
    let project = |policy| Projection {
        ring,
        policy,
        u,
        state,
        visible: &player.visible,
        revealed: &player.discovered,
        prefer_land: (automated || player.human_difficulty.is_none())
            && (r.unit(u.kind).domain == c6_rules::Domain::Land
                || prepared.land_remaining.is_some()),
    };
    let influence = military_influence.then(|| project(MovementPolicy::KNOWN.route));
    let (goal, bound, fields) = match target {
        Target::Candidate {
            end: goal, path, ..
        } => {
            candidate = Some(path);
            (Some(goal), None, None)
        }
        Target::Test(_) | Target::Ring(..) => unreachable!("converted to an order above"),
        Target::Order { goal, policy, .. } => {
            if policy.attack == AttackPermission::Preview
                && goal.is_none_or(|p| {
                    p.index() >= state.board().plot_count() || !player.visible.contains(p.index())
                })
            {
                return false;
            }
            projection = Some(project(policy));
            (
                goal,
                (goal.is_none() && ring.is_none()).then_some(
                    if policy.exploration == Exploration::None {
                        2
                    } else {
                        1
                    },
                ),
                None,
            )
        }
        Target::Restricted(p, _) | Target::Plot(p) => (Some(p), None, None),
        Target::AttackReach | Target::MilitaryInfluence { .. } | Target::ScoutCaptureReach => {
            (None, Some(1), None)
        }
        Target::ExplorationReach(_) => (None, Some(1), None),
        Target::Reach(n) => (None, Some(n), None),
        Target::Frontier(f) => (None, None, Some(f)),
        #[cfg(test)]
        Target::ExhaustiveFrontier => (None, None, None),
    };
    let geom = state.board().geometry();
    if goal.is_some_and(|g| g.index() >= geom.plot_count()) {
        return false;
    }
    let cursor = prepared.cursor;
    let land_remaining = prepared.land_remaining;
    let Some(setup::Refill {
        mut profile,
        landing,
        commanders,
        emergencies,
        maximum,
    }) = prepared.finish(state, u, view)
    else {
        return false;
    };
    let Some((nav, regions)) = nav.open(state, u.owner, view) else {
        return false;
    };
    // PathDestValid checks the actual destination even on a replan
    // to this turn's stop. Intermediate steps still use the observer's map.
    if let Some(goal) = goal
        && let Some(policy) = policy
        && policy.knowledge != Knowledge::Observed
        && policy.attack == AttackPermission::None
        && state
            .players()
            .get(u.owner)
            .is_some_and(|p| p.human_difficulty.is_none())
    {
        // Placement checks live borders even for a fogged turn stop.
        // If denied, UpdatePathCache retries the original destination.
        let owner = state.board().owner(goal);
        let closed = !super::can_enter_territory(state, u.owner, owner);
        let tile = nav.beyond(goal);
        if tile.blocked()
            || profile.moving_members().any(|m| {
                m.denied_by(closed, owner)
                    || !m.ocean && state.board().terrain(goal) == c6_rules::Terrain::Ocean
                    || !m.can_embark && m.embarked_at(tile)
                    || m.domain == c6_rules::Domain::Sea && !tile.sea()
            })
        {
            return false;
        }
        // A rival on the religious layer invalidates even a fogged
        // first-turn stop. Retry the original destination so the path
        // can continue through that tile until contact (53, 1302157).
        if profile.lead.stack == c6_rules::UnitDef::RELIGIOUS
            && state.units_at(goal).any(|id| {
                state.units().get(id).is_some_and(|v| {
                    v.owner != u.owner && state.rules().unit(v.kind).religious_strength > 0
                })
            })
        {
            return false;
        }
        // Placement uses CAN_SEE_PLOT without MUST_BE_AT_WAR. A foreign
        // unit blocks a non-attack stop even in fog (54, 1695320 and 56, 1730780).
        if profile.formations & c6_rules::UnitDef::PRIMARY != 0
            && !policy.ignore_stacking
            && state.units_at(goal).any(|id| {
                state.units().get(id).is_some_and(|v| {
                    v.owner != u.owner && state.rules().unit(v.kind).on_primary_layer()
                })
            })
        {
            return false;
        }
        let district = nav
            .map
            .site(goal)
            .guarded(u.owner, |host| state.is_at_war(u.owner, host));
        if profile
            .moving_members()
            .any(|m| m.blocked_district(district))
        {
            return false;
        }
    }
    if capture_reach || military_influence {
        profile.zoc = false;
    }
    if let Some(g) = goal
        && landing.is_none()
        && g != start
        && if policy.is_some_and(|p| !p.ordinary()) {
            !regions.connected_terrain(geom, &nav, &profile, start, g)
        } else {
            !regions.connected(geom, &nav, &profile, start, g) || nav.conflict(&profile, g)
        }
    {
        return false;
    }
    // MoveTo tests the first node for combat before applying the ZoC
    // lock. Price the entire attack search with the formation balance,
    // or a detour starting next turn can underbid a legal adjacent hit.
    let remaining = if cursor.moved_into_zoc && projection.is_some_and(|p| p.can_attack()) {
        super::escorts::balance_in(state, *u, NavView::Actual)
            .map_or(cursor.movement, |group| group.movement)
    } else {
        cursor.movement
    };
    let fresh = !cursor.has_moved && remaining == cursor.movement_start;
    let mut min_edge = regions.minimum(&nav, &profile, start);
    if let Some((land, _)) = landing.as_deref() {
        min_edge = min_edge.min(regions.minimum(&nav, land, start));
    }
    if fresh && !remaining.is_zero() {
        min_edge = min_edge.min(remaining.q8());
    }
    let frontier = if military_influence || goal.is_none() && bound.is_none() && ring.is_none() {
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
            let Some(field) = fields.distances(geom, &nav, regions, &profile, start, cap) else {
                return false;
            };
            Some(field)
        }
        _ => None,
    };
    let hazard_sight = if automated
        || state
            .players()
            .get(u.owner)
            .is_some_and(|p| p.human_difficulty.is_none())
    {
        state
            .players()
            .get(view.observer().unwrap_or(u.owner))
            .map(|p| (&p.visible, if frontier_hint { None } else { goal }))
    } else {
        None
    };
    let q = Query {
        costs: profile
            .partners()
            .next()
            .is_none()
            .then(|| nav.map.costs(profile.lead))
            .flatten(),
        hazard_sight,
        avoid_hostile,
        projection,
        avoid,
        landing,
        commanders,
        emergencies,
        nav,
        field,
        geom,
        profile,
        goal,
        bound,
        max_mp: maximum.q8().max(1),
        min_edge,
        attack_reach,
        military_influence: influence,
        ranged_influence,
        pack_tie: maximum.max(remaining).q8() <= u16::MAX as u32,
        fresh,
        landing_start: prepared.landing_start,
    };
    let origin = Arrival {
        plot: start,
        turn: 0,
        remaining,
        unit_remaining: Some(u.movement),
        exit_cost: Mp::ZERO,
        embarked: u.embarked,
        tunnel: false,
        // A new search can start partway through a friendly stack. The
        // formation must leave it before refilling (Standard 46, 265946).
        can_stop: projection.is_none()
            || goal.is_none() && ring.is_none()
            || !super::orders::crowded(state, u),
        land_remaining,
    };
    let capacity = maximum
        .max(remaining)
        .max(land_remaining.unwrap_or(Mp::ZERO));
    // Ordered paths refill from path_base. The lead's personal balance
    // still gets commander bonuses in lead_refill. Reach and A* also
    // need those bonuses when calculating the formation allowance.
    let unescorted = q.profile.escort[0].is_none();
    let solo = unescorted && q.commanders.is_empty();
    if let Some(mode) = projection {
        if let Some(g) = goal
            && !s.connectivity.may_reach(&q, start, g)
        {
            return false;
        }
        let found = if !unescorted {
            ordered::walk::<false, false>(&q, s, origin, &mode)
        } else {
            test && solo && ordered::probe(&q, s, origin, &mode)
                || ordered::walk::<true, false>(&q, s, origin, &mode)
        };
        if !found {
            regions.distrust();
        }
        return found;
    }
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
    let found = if solo {
        walk::<SINGLE, true>(&q, s, origin, capacity, frontier, limit)
    } else {
        walk::<SINGLE, false>(&q, s, origin, capacity, frontier, limit)
    };
    if !found
        && !s.skipped_hazard
        && projection.is_none()
        && avoid.is_none()
        && goal.is_some()
        && limit == usize::MAX
    {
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
        let from = q.nav.tile(p);
        if label.parent != NONE && from.no_transit() {
            return None;
        }
        q.expand::<false, false>(s, id, label, from, to, dir);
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
    s.ordered.open.clear();
    s.reset(
        geom.plot_count(),
        bound.filter(|_| q.military_influence.is_none()),
        capacity,
    );
    s.insert::<SOLO>(q, origin, NONE);
    let mut expanded = 0usize;
    while let Some(id) = s.pop(q) {
        let label = s.labels[id as usize];
        if label.stale {
            continue;
        }
        let a = label.at;
        if goal == Some(a.plot) && a.can_stop
            || q.military_influence.is_none()
                && a.can_stop
                && frontier.is_some_and(|seen| {
                    q.field
                        .map_or_else(|| borders_fog(geom, seen, a.plot), |f| f.goal(a.plot))
                })
        {
            s.path(id);
            return true;
        }
        // Placement checks the live layer before PlotsOnly receives
        // a position. A revealed invalid location also blocks transit
        // through it, even in fog (Windows 56, 1456286).
        if q.military_influence.is_some_and(
            |Projection {
                 state, u: mover, ..
             }| mover.embarked && embarked_defender(state, mover, a.plot),
        ) {
            continue;
        }
        // PlotsOnly filters spent firing positions when reporting them.
        // They still participate in the pathfinder's open-list ordering.
        if bound.is_some()
            && !(q.ranged_influence && a.remaining.is_zero())
            && a.can_stop
            && a.plot != start
            && s.emitted[a.plot.index()] != s.generation
            // BreadthFirstPlanningNodeAdd allows transit through a neutral
            // stack but only reports a friendly stack led by our own unit.
            && !q.military_influence.is_some_and(|Projection {state, u: mover,..}| {
                nav.conflict(&q.profile, a.plot)
                    && state.units_at(a.plot)
                        .filter_map(|id| state.units().get(id))
                        .find(|u| state.rules().unit(u.kind).on_primary_layer())
                        .is_some_and(|u| u.owner != mover.owner)
            })
        {
            s.positions[a.plot.index()] = s.results.len() as u32;
            s.results.push(a);
            s.emitted[a.plot.index()] = s.generation;
        }
        if a.remaining.is_zero() && (SINGLE || bound.is_some_and(|n| a.turn + 1 >= n)) {
            continue;
        }
        // BreadthFirstPathValid admits an occupied endpoint, but never
        // expands through a visible defender, even with flag 0x200.
        if q.military_influence.is_some()
            && (nav.defended(q.profile.formations, a.plot)
                || frontier.is_some_and(|f| !f.contains(a.plot.index())))
        {
            continue;
        }
        if q.avoid_hostile && nav.hostile(a.plot) {
            continue;
        }
        if SINGLE
            && q.attack_reach
            && SOLO
            && a.unit_remaining
                .is_none_or(|mp| mp <= Mp::from_q8(q.min_edge))
        {
            continue;
        }
        if expanded >= limit {
            return false;
        }
        expanded += 1;
        let from = nav.tile(a.plot);
        if label.parent != NONE && from.no_transit() {
            continue;
        }
        // Keep the fixed six directions contiguous and ordered before
        // additional portal edges. Each expansion decodes its origin once.
        let mut visit = |dir, to: PlotId| {
            if to.is_some() && to != start {
                q.expand::<SINGLE, SOLO>(s, id, label, from, to, dir);
            }
        };
        for (dir, to) in geom.neighbors_raw(a.plot).into_iter().enumerate() {
            visit(dir, to);
        }
        // BreadthFirstSearch uses the same live portal children as
        // MoveTo. The first unknown exit is reachable (53, turn 433).
        if q.military_influence.is_some() {
            for &to in nav.map.exits(a.plot) {
                visit(6, to);
            }
        } else {
            for to in nav.portals(a.plot) {
                visit(6, to);
            }
        }
    }
    bound.is_some()
}

#[cfg(test)]
pub(crate) fn move_to<'a>(
    state: &GameState,
    rt: &'a mut SimRuntime,
    u: &Unit,
    goal: PlotId,
) -> Option<&'a [Arrival]> {
    rt.search(|nav, paths| {
        run::<false>(
            state,
            nav,
            paths,
            u,
            NavView::Observed(u.owner),
            Target::Order {
                goal: Some(goal),
                policy: RoutePolicy::MOVE,
                avoid: None,
            },
            usize::MAX,
            None,
        )
    })
}

mod api;
pub use api::{find_path, reachable_plots, route, tactical_reach};

#[cfg(test)]
mod equivalence;
#[cfg(test)]
mod tests;
