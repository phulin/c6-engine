//! Formation MoveTo uses weighted edge scores and a null heuristic.
//! Continuing immediately and ending the activation voluntarily share
//! a priority but have different known costs.
use super::*;
use crate::movement::navigation::PlotFlags;
impl Projection<'_> {
    pub(super) fn stacked(&self, mask: u16, p: PlotId) -> bool {
        let mut occupants = crate::movement::profile::Occupants::default();
        for u in self
            .state
            .units_at(p)
            .filter_map(|id| self.state.units().get(id))
        {
            // Same-faith religious units count toward the stop penalty even
            // when a MoveTo path may pass through them (Windows 59, 814156).
            if mask & c6_rules::UnitDef::RELIGIOUS != 0
                && self.state.rules().unit(u.kind).stack_bit() == c6_rules::UnitDef::RELIGIOUS
                && crate::movement::orders::friendly_slot(self.state, self.u, u)
            {
                return true;
            }
            occupants.add(
                self.state.rules().unit(u.kind),
                u.owner == self.u.owner,
                self.state.is_at_war(self.u.owner, u.owner),
                false,
            );
        }
        occupants.conflict(mask)
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    at: Arrival,
    parent: u32,
    known: u32,
    total: u32,
    no_refill: bool,
    // A full arrival records which directions might benefit from waiting.
    // The seventh bit covers all portal exits. Start conservatively on
    // first insertion and after a decrease.
    retry: u8,
}

// Each total has one circular list, starting at the cheap (pop) end.
// Removing a label leaves its path record intact for its descendants.
#[derive(Clone, Copy, Debug)]
struct Links {
    prev: u32,
    next: u32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Queue {
    nodes: Vec<Node>,
    // Consecutive children often have the same price. Pops and
    // decreases can move groups, so validate the index on every hit.
    last_group: usize,
    links: Vec<Links>,
    // Distinct totals, most expensive first. Military influence reuses
    // this vector separately as a flat open list of its own labels.
    pub(super) open: Vec<(u32, u32)>,
}

impl Queue {
    fn clear(&mut self) {
        self.nodes.clear();
        self.links.clear();
        self.open.clear();
    }

    fn splice_before(&mut self, next: u32, id: u32) {
        let prev = self.links[next as usize].prev;
        self.links[id as usize] = Links { prev, next };
        self.links[prev as usize].next = id;
        self.links[next as usize].prev = id;
    }

    // Mirror queue::insertion inside one total. Decreases can leave the
    // known costs out of order, so scan strictly from the chosen end.
    fn insert_tie(&mut self, i: usize, id: u32, from_tail: bool) {
        let head = self.open[i].1;
        let cost = self.nodes[id as usize].known;
        let mut next = head;
        if from_tail {
            loop {
                let prev = self.links[next as usize].prev;
                if self.nodes[prev as usize].known <= cost {
                    break;
                }
                next = prev;
                if next == head {
                    self.open[i].1 = id;
                    break;
                }
            }
        } else {
            while self.nodes[next as usize].known < cost {
                next = self.links[next as usize].next;
                if next == head {
                    self.splice_before(head, id);
                    return;
                }
            }
            if next == head {
                self.open[i].1 = id;
            }
        }
        self.splice_before(next, id);
    }

    fn push(&mut self, node: Node, wait: bool) -> u32 {
        let id = self.nodes.len() as u32;
        let total = node.total;
        self.nodes.push(node);
        self.links.push(Links { prev: id, next: id });
        let i = if self
            .open
            .get(self.last_group)
            .is_some_and(|&(t, _)| t == total)
        {
            self.last_group
        } else {
            self.open.partition_point(|&(t, _)| t > total)
        };
        self.last_group = i;
        let fresh = i == self.open.len() || self.open[i].0 != total;
        if fresh {
            self.open.insert(i, (total, id));
        }
        // Adding the full arrival and its wait changes neither end
        // between the two tied insertions. XP2 compares distances as floats.
        let from_tail =
            ((self.open[0].0 - total) as f32) < (total - self.open.last().unwrap().0) as f32;
        if !fresh {
            self.insert_tie(i, id, from_tail);
        }
        if wait {
            let mut partial = node;
            partial.known = add(total, node.at.remaining.q8().saturating_mul(PRICE_SCALE));
            partial.at.remaining = Mp::ZERO;
            self.nodes.push(partial);
            self.links.push(Links { prev: id, next: id });
            // When both extremes have the same total, XP2 still checks
            // the expensive endpoint before choosing the cheaper end.
            let tail = self.links[self.open[i].1 as usize].prev;
            if fresh && partial.known > total
                || self.open.len() == 1 && partial.known > self.nodes[tail as usize].known
            {
                self.splice_before(self.open[i].1, id + 1);
            } else {
                self.insert_tie(i, id + 1, from_tail);
            }
        }
        id
    }

    #[inline(always)]
    fn unlink(&mut self, i: usize, id: u32) {
        let Links { prev, next } = self.links[id as usize];
        if next == id {
            self.open.remove(i);
        } else {
            if self.open[i].1 == id {
                self.open[i].1 = next;
            }
            self.links[prev as usize].next = next;
            self.links[next as usize].prev = prev;
        }
    }

    fn improve(&mut self, id: u32, mut node: Node) {
        let old = self.nodes[id as usize];
        // A cheaper parent changes the balance, but children in fog still
        // refill in the first discovery domain (Windows 60, 604544 and 61, 688244).
        node.no_refill = old.no_refill;
        node.at.embarked = old.at.embarked;
        self.nodes[id as usize] = node;
        if self.links[id as usize].next == NONE {
            return;
        }
        let i = self.open.partition_point(|&(t, _)| t > old.total);
        self.unlink(i, id);
        // A decrease passes strictly larger totals only. Join the
        // expensive end even when the wait at that end costs more.
        let j = i + self.open[i..].partition_point(|&(t, _)| t > node.total);
        if j < self.open.len() && self.open[j].0 == node.total {
            self.splice_before(self.open[j].1, id);
        } else {
            self.links[id as usize] = Links { prev: id, next: id };
            self.open.insert(j, (node.total, id));
        }
    }

    fn pop(&mut self) -> Option<(u32, Node)> {
        let &(_, id) = self.open.last()?;
        self.unlink(self.open.len() - 1, id);
        self.links[id as usize].next = NONE;
        Some((id, self.nodes[id as usize]))
    }
}

// Bits 0..=6 are directions. A flat fog move can make a wait eligible
// for the goal test without leaving a direction worth expanding.
const SETTLE_ONLY: u8 = 1 << 7;
const BASE: u32 = 2 * 256;
const WATER_PENALTY: u32 = 1000;
const PRICE_SCALE: u32 = 1000;

pub(super) fn edge_score(q: &Query<'_>, mode: &Projection<'_>, at: Arrival, cost: Mp) -> u32 {
    let p = at.plot;
    let flags = q.nav.flags(p);
    score_step(q, mode, at, cost, flags, q.nav.masked_tile(p, flags))
}

#[inline]
fn score_step(
    q: &Query<'_>,
    mode: &Projection<'_>,
    at: Arrival,
    cost: Mp,
    flags: PlotFlags,
    tile: TileNav,
) -> u32 {
    let p = at.plot;
    let known = flags.revealed();
    let mut extras = u32::from(!known && !mode.policy.exploring());
    if at.remaining.is_zero() {
        extras += 4;
        if known {
            if mode.policy.exploring() && !tile.hills() {
                extras += 300;
            }
            // PathCost checks ownership, even inside allied territory.
            if !flags.owned() {
                extras += 3;
            }
            // GetFriendlyUnitsOfTypeCount ignores sight. A peaceful warrior
            // in fog adds the same stop penalty as one in view (Standard
            // seed 43, 25060). It never supplies control or sight.
            if !q.planning()
                && !mode.policy.ignore_stacking
                && mode.state.has_any_unit(p)
                && (q.nav.conflict(&q.profile, p) || mode.stacked(q.profile.formations, p))
            {
                extras += 1_000_000;
            }
        }
    }
    if mode.policy.exploring() {
        let unseen = q.nav.unseen_neighbors(p);
        extras += 10 * (7 - unseen - u32::from(!known));
    }
    if known && tile.water() && mode.prefer_land {
        extras += WATER_PENALTY;
    }
    cost.q8()
        .saturating_mul(PRICE_SCALE)
        .saturating_add(BASE + extras * 256)
}

fn add(cost: u32, extra: u32) -> u32 {
    cost.saturating_add(extra).min(i32::MAX as u32)
}

// Price a river-free approach on the same terrain. A refill caps the
// charge in either domain, except that a zero refill pays full price.
fn minimum_goal_entry(q: &Query<'_>, mode: &Projection<'_>, to: PlotId) -> u32 {
    let tile = q.nav.tile(to);
    let mut price = q
        .nav
        .minimum_entry(&q.profile, to)
        .unwrap_or_else(|| tile.minimum());
    for water in [false, true] {
        let refill = q.profile.path_base(water);
        if !refill.is_zero() {
            price = price.min(refill);
        }
    }
    let water = if mode.prefer_land && tile.water() {
        WATER_PENALTY * 256
    } else {
        0
    };
    BASE + price.q8() * PRICE_SCALE + water
}

// Specialization of ordered_step for an empty, uncontrolled edge with
// no domain or shore transition. Path timing pays any pending exit
// charge. The member's own movement pays only the cached terrain price.
#[inline(always)]
fn cached_arrival(
    q: &Query<'_>,
    departure: Arrival,
    to: PlotId,
    water: bool,
    initial: bool,
    step: Mp,
    limit: Mp,
) -> Option<(Arrival, Mp)> {
    let available = departure.remaining;
    let charge = step + departure.exit_cost;
    let now = !available.is_zero() && (available >= charge || initial && q.fresh);
    if !now && !departure.can_stop {
        return None;
    }
    let mp = if now {
        available
    } else if available.is_zero() {
        q.profile.path_base(water)
    } else {
        Mp::ZERO
    };
    let price = if mp.is_zero() { charge } else { charge.min(mp) };
    if price > limit {
        return None;
    }
    Some((
        Arrival {
            plot: to,
            turn: departure.turn + u32::from(!now),
            remaining: mp - charge,
            unit_remaining: departure.unit_remaining.map(|balance| {
                (if now {
                    balance
                } else {
                    q.lead_refill(departure, departure.embarked)
                }) - step
            }),
            exit_cost: Mp::ZERO,
            tunnel: false,
            can_stop: true,
            ..departure
        },
        price,
    ))
}

// Empty, revealed solo crossing with a known terrain price. The path
// and the member charge different balances when changing domains.
#[inline]
fn cached_shore(
    q: &Query<'_>,
    a: Arrival,
    to: PlotId,
    from: TileNav,
    tile: TileNav,
    initial: bool,
    step: Mp,
    limit: Mp,
) -> Option<(Arrival, Mp)> {
    let charge = step + a.exit_cost;
    let now = !a.remaining.is_zero() && (a.remaining >= charge || initial && q.fresh);
    if !now && (!a.can_stop || q.bound.is_some_and(|n| a.turn + 1 >= n)) {
        return None;
    }
    let base = q.profile.path_base(tile.water());
    let mp = if now {
        a.remaining
    } else if a.remaining.is_zero() {
        base
    } else {
        Mp::ZERO
    };
    let price = if mp.is_zero() { charge } else { charge.min(mp) };
    if price > limit {
        return None;
    }
    let embarked = q.profile.lead.embarked_at(tile);
    let exit_cost = if mp >= charge
        && q.profile.lead.can_embark
        && q.profile.lead.prices_shore_tiles(from, tile)
    {
        mp - base
    } else {
        Mp::ZERO
    };
    Some((
        Arrival {
            plot: to,
            turn: a.turn + u32::from(!now),
            remaining: mp - charge,
            unit_remaining: a.unit_remaining.map(|balance| {
                let mut pool = if now {
                    balance
                } else {
                    q.lead_refill(a, a.embarked)
                };
                if a.embarked != embarked {
                    pool = pool.min(q.lead_refill(Arrival { embarked, ..a }, a.embarked));
                }
                pool - step
            }),
            exit_cost,
            embarked,
            tunnel: false,
            can_stop: true,
            land_remaining: None,
        },
        price,
    ))
}

/// TestMoveTo only needs to know whether a path exists. Expand the plots
/// nearest the goal first, using only ones where the unit could wait. The
/// weighted search visits every one of them too, whatever its route there,
/// and can always continue from it. A failure here proves nothing.
pub(super) fn probe(
    q: &Query<'_>,
    s: &mut PathScratch,
    origin: Arrival,
    mode: &Projection<'_>,
) -> bool {
    origin.can_stop
        && q.goal.is_some()
        && q.profile.never_stalls()
        && walk::<true, true>(q, s, origin, mode)
}

pub(super) fn walk<const SOLO: bool, const PROBE: bool>(
    q: &Query<'_>,
    s: &mut PathScratch,
    origin: Arrival,
    mode: &Projection<'_>,
) -> bool {
    if q.planning() {
        walk_mode::<SOLO, PROBE, true>(q, s, origin, mode)
    } else {
        walk_mode::<SOLO, PROBE, false>(q, s, origin, mode)
    }
}

// A planner records even dominated approaches. Specializing once per
// search lets point orders skip the visit and defender checks entirely.
fn walk_mode<const SOLO: bool, const PROBE: bool, const PLANNING: bool>(
    q: &Query<'_>,
    s: &mut PathScratch,
    origin: Arrival,
    mode: &Projection<'_>,
) -> bool {
    s.reset(q.geom.plot_count(), None, Mp::ZERO);
    let queue = &mut s.ordered;
    queue.clear();
    let planning = PLANNING;
    let slowed = q
        .nav
        .control_zones(&q.profile, q.profile.lead.started_embarked);
    s.visits.clear();
    if SOLO
        && !planning
        && mode.ring.is_none()
        && let Some(goal) = q.goal
        && goal != origin.plot
    {
        // A blocked final placement can never succeed without either
        // stacking exemption. A visible defender needs an attacker.
        if !mode.policy.ignore_future
            && !mode.policy.ignore_stacking
            && q.nav.conflict(&q.profile, goal)
        {
            return false;
        }
        if !q.profile.lead.projects_attack
            && mode.visible.contains(goal.index())
            && (q.nav.flags(goal).guarded() == Some(true)
                || q.nav.occupants(goal).defender(q.profile.formations))
        {
            return false;
        }
    }
    if planning {
        s.visits.push(Visit {
            at: origin,
            parent: origin.plot,
            first: true,
            defended: false,
        });
    }
    queue.push(
        Node {
            at: origin,
            parent: NONE,
            total: 0,
            known: 0,
            no_refill: false,
            retry: u8::MAX,
        },
        false,
    );
    let goal = q.goal.unwrap_or(PlotId::NONE);
    let mut finish_at = u32::MAX;
    let mut goal_id = NONE;
    while let Some((id, node)) = queue.pop() {
        // A voluntary stop has no children in a one-turn scout flood.
        // It still participates in the open-list ordering of equal costs.
        // PlotsOnly publishes each position once, at the full node.
        let mut directions = u8::MAX;
        if node.known != node.total {
            // Waits immediately follow their original full node in storage.
            // A decrease replaces just the full node, invalidating its hint.
            let full = &queue.nodes[id as usize - 1];
            if planning && mode.policy.exploring() {
                continue;
            }
            if SOLO && full.total == node.total {
                directions = full.retry;
                if directions == 0 || directions == SETTLE_ONLY && node.total < finish_at {
                    continue;
                }
            }
        }
        let p = node.at.plot;
        let settled = node.total >= finish_at;
        if settled
            || node.at.can_stop
                && (p == goal
                    || mode.ring.is_some_and(|(center, range)| {
                        mode.revealed.contains(p.index())
                            && q.geom.distance(p, center) == range
                            && q.nav.passable(&q.profile, p)
                    }))
        {
            let mut end = if settled {
                queue.nodes[goal_id as usize]
            } else {
                node
            };
            while end.parent != NONE {
                s.results.push(end.at);
                end = queue.nodes[end.parent as usize];
            }
            s.results.reverse();
            return true;
        }
        // The planner lists stops when removed from the weighted open
        // list. Combat positions instead arrive during LinkChild, even
        // when another path already reached that tile more cheaply.
        if planning {
            s.positions[p.index()] = s.results.len() as u32;
            s.results.push(Arrival {
                can_stop: node.parent == NONE || !q.nav.conflict(&q.profile, p),
                ..node.at
            });
            s.emitted[p.index()] = s.generation;
            if node.at.remaining.is_zero() && q.bound == Some(node.at.turn + 1) {
                continue;
            }
            if node.parent != NONE && q.nav.occupants(p).defender(q.profile.formations) {
                continue;
            }
        }
        // Flags 0x115 and 0x9001 reject expansion *from* an unrevealed
        // position. The position itself still participates in the list.
        let source = q.nav.flags(p);
        let revealed = source.revealed();
        // PathValid tests access again on departure under flag 1, even
        // for a unit that can enter foreign territory without a treaty.
        if mode.policy.known_only() && (!revealed || node.parent != NONE && source.closed()) {
            continue;
        }
        let controlled = planning
            && node.parent != NONE
            && q.nav.in_control_zone(&q.profile, p, origin.embarked);
        let from = q.nav.masked_tile(p, source);
        if node.parent != NONE && from.no_transit()
            // PathValid flag 0x2 tests the actual owner of the parent,
            // including territory beyond the revealed frontier.
            || mode.policy.avoid_hostile && source.hostile()
            || mode.policy.exploration == Exploration::AvoidHostile && source.explored() && source.hostile()
        {
            continue;
        }
        let neighbors = q.geom.neighbors_raw(p);
        // An edge can use at best the road under the departing unit. A
        // frontier step can charge just the exit cost, and a fresh unit
        // can spend less than the price. Refills are whole moves (a zero
        // refill pays full price). Split formations have a second balance.
        let mut floor = Mp::ZERO;
        if SOLO && !PROBE && !planning {
            floor = if revealed { from } else { q.nav.beyond(p) }.minimum();
            for cap in [node.at.remaining, node.at.exit_cost] {
                if !cap.is_zero() {
                    floor = floor.min(cap);
                }
            }
        }
        // Only a land member embarking checks for nearby shallow water.
        // Returning from fog can reset the departure domain below.
        let check_shore = !SOLO
            || q.profile.lead.domain == c6_rules::Domain::Land && (!revealed || !node.at.embarked);
        let terrain = q
            .costs
            .filter(|_| {
                SOLO && revealed
                    && source.explored()
                    && node.at.embarked == q.profile.lead.embarked_at(from)
            })
            .map(|rows| &rows[p.index()]);
        // Even a tiny unused balance is charged on a wait. Below two
        // Q8 units the ordinary stop penalty alone can outweigh it.
        let mut retry = if !SOLO
            || PROBE
            || planning
            || node.at.remaining.q8() < 2
            || node.parent == NONE
            || mode.policy.exploring()
        {
            u8::MAX
        } else {
            0
        };
        // In deep fog the path holds the first step's domain. Ordinary
        // neighbors are flat in that domain, including the personal price.
        // An exit charge replaces the path price, so leave it to ordered_step.
        let flat_fog = SOLO
            && !PROBE
            && !planning
            && !revealed
            && mode.policy.knowledge != Knowledge::Observed
            && node.at.exit_cost.is_zero()
            && (node.at.turn != 0 || q.avoid.is_none())
            && match q.profile.lead.domain {
                c6_rules::Domain::Land => !node.at.embarked || q.profile.lead.can_embark,
                c6_rules::Domain::Sea => !node.at.embarked,
                c6_rules::Domain::Air => false,
            };
        let base = node.known + BASE;
        let cheapest = base + floor.q8() * PRICE_SCALE;
        // PathNodeExtraChildrenCount enumerates the live portal
        // links even beyond the frontier (Windows 56, 1430863).
        let exits = q.nav.map.exits(p);
        // Check the six score bounds together before looking up any
        // terrain or visibility. A goal can still fail a placement check.
        // Keep the per-edge check below for portals and repeated neighbors
        // on small wrapped maps.
        if SOLO && !PROBE && !planning {
            let heads = s.heads.as_chunks::<2>().0;
            let keep = |to: PlotId| {
                heads
                    .get(to.index())
                    .is_some_and(|&[(stamp, _), (_, best)]| {
                        (stamp != s.generation) | (best > cheapest) | (to == goal)
                    })
            };
            let mut candidates = 1 << 6;
            for (dir, to) in neighbors.into_iter().enumerate() {
                candidates |= u8::from(keep(to)) << dir;
            }
            directions &= candidates;
        }
        // Lowest bit first preserves the direction order. Leave bit 6
        // set until all portal exits have been considered.
        let mut directions = directions & if exits.is_empty() { 0x3f } else { 0x7f };
        // For an ordinary unknown child of a fog node the charge, arrival
        // balances and score depend only on this departure. Keep special
        // destinations and visibility transitions on the ordinary path.
        let fog_step = if flat_fog
            && directions != 0
            && !mode.policy.exploring()
            && mode.policy.exploration != Exploration::CampPatrol
        {
            let water = node.at.embarked || q.profile.lead.domain == c6_rules::Domain::Sea;
            cached_arrival(q, node.at, p, water, node.parent == NONE, Mp::ONE, Mp::MAX).map(
                |(mut at, mp)| {
                    if node.no_refill && node.at.remaining.is_zero() {
                        at.remaining = Mp::ZERO;
                    }
                    // Both endpoints are unknown. Outside exploration, the
                    // price of an unknown stop is independent of its plot.
                    let value = score_step(q, mode, at, mp, source, from);
                    (at, add(node.known, value))
                },
            )
        } else {
            None
        };
        let mut portals = exits.iter();
        while directions != 0 {
            let dir = directions.trailing_zeros() as usize;
            let to = if dir == 6 {
                let Some(&to) = portals.next() else { break };
                if mode.policy.knowledge == Knowledge::Observed
                    && (!revealed || !mode.revealed.contains(to.index()))
                {
                    continue;
                }
                to
            } else {
                directions &= directions - 1;
                neighbors[dir]
            };
            if to.is_none() || to == origin.plot {
                continue;
            }
            // MoveTo keeps one label per plot. Keep its best score in
            // the unused domain slot so rejection needn't load the node.
            // Leave that slot's generation untouched for other searches.
            let [slot, (_, best)] = &mut s.heads.as_chunks_mut::<2>().0[to.index()];
            let seen = slot.0 == s.generation;
            let dominated = !PROBE && seen && *best <= cheapest;
            let bounded = !PROBE && seen && !planning && goal != to;
            if bounded && dominated {
                continue;
            }
            let flags = q.nav.flags(to);
            let known = flags.revealed();
            let (at, score, no_refill) = if let Some((at, score)) = fog_step
                && !known
                && dir < 6
                && !flags.explored()
                && flags.empty()
                && !slowed(to)
            {
                retry |= SETTLE_ONLY;
                // An ordinary deep-fog step always costs one movement point.
                // Waiting adds the unused balance and cannot avoid a stack
                // penalty on an unknown child. Leave the wait in the queue.
                if bounded && score >= *best {
                    continue;
                }
                (Arrival { plot: to, ..at }, score, node.no_refill)
            } else {
                let masked = q.nav.masked_tile(to, flags);
                let mut limit = Mp::MAX;
                if bounded {
                    let mut budget = *best - base - 1;
                    if known && mode.prefer_land && masked.water() {
                        if budget < WATER_PENALTY * 256 {
                            continue;
                        }
                        budget -= WATER_PENALTY * 256;
                    }
                    limit = Mp::from_q8(budget / PRICE_SCALE);
                    if limit < floor {
                        continue;
                    }
                }
                let cached = if SOLO && !PROBE && !planning && dir < 6 && known && flags.explored()
                {
                    terrain.map(|row| row[dir])
                } else {
                    None
                };
                if let Some(raw) = cached {
                    // This matches the cached domain. Occupants and closed
                    // borders can only further restrict terrain admission.
                    if raw == u16::MAX {
                        continue;
                    }
                    // A fresh mover may pay only its balance. A later refill
                    // costs at least one MP, on top of a voluntary wait.
                    let cap = if node.parent == NONE && !node.at.remaining.is_zero() {
                        node.at.remaining
                    } else {
                        node.at.remaining + Mp::ONE
                    };
                    if u32::from(raw) > limit.q8() && limit < cap {
                        continue;
                    }
                }
                // AddReachablePosition checks placement even at the frontier.
                // Preserve the observed occupancy and control masks.
                let tile = if mode.policy.exploration == Exploration::CampPatrol && !known {
                    q.nav.beyond(to)
                } else {
                    masked
                };
                if q.blocked_by_fire(tile, to) {
                    continue;
                }
                // Placement checks embarked defenders even through fog on a
                // revealed water tile. Keep their other effects out of sight.
                let hidden_defender = known
                    && !flags.visible()
                    && tile.water()
                    && mode.u.embarked
                    && embarked_defender(mode.state, mode.u, to);
                // PathValid blocks at a hostile city or defender only in sight.
                // One in fog can be an intermediate step (Standard 55583 and
                // 69854), but not for a ranged unit, which IsValidLocation
                // rejects anywhere explored (Standard 44, 131934 and 45, 204042),
                // even at an encampment (43, 215626) or as part of an escort.
                let mut guarded = flags.guarded();
                if !planning && guarded == Some(true) && !flags.visible() && q.projection.is_some()
                {
                    if q.profile.moving_members().any(|m| m.ranged_dominant) {
                        continue;
                    }
                    if goal != to {
                        guarded = None;
                    }
                }
                let defended = planning
                    && (guarded == Some(true)
                        || q.nav.occupants(to).defender(q.profile.formations));
                if controlled && !defended {
                    continue;
                }
                let mut departure = node.at;
                let mut no_refill = false;
                // The cached price already includes terrain and river rules.
                // Keep occupancy, control, domain changes and fog on ordered_step.
                let (mut at, mut cost) = if let Some(raw) = cached
                    && guarded.is_none()
                    && flags.empty()
                    && !hidden_defender
                    && from.water() == tile.water()
                    && departure.embarked == q.profile.lead.embarked_at(tile)
                    && !slowed(to)
                {
                    if q.profile
                        .lead
                        .denied_by(flags.closed(), q.nav.map.site(to).owner)
                    {
                        continue;
                    }
                    let step = Mp::from_q8(raw.into());
                    let charge = step + departure.exit_cost;
                    let available = departure.remaining;
                    // A wait can gain by capping an expensive step at the
                    // refill or avoiding a stack penalty. Ordinary stops add
                    // at most 7 * 256, covered by the unused balance above.
                    if retry != u8::MAX
                        && charge >= available
                        && (mode.state.has_any_unit(to)
                            || charge > available + q.profile.path_base(tile.water()))
                    {
                        retry |= 1 << dir;
                    }
                    let Some(arrival) = cached_arrival(
                        q,
                        departure,
                        to,
                        tile.water(),
                        node.parent == NONE,
                        step,
                        limit,
                    ) else {
                        continue;
                    };
                    arrival
                } else if cached.is_some()
                    && guarded == Some(false)
                    && q.profile.lead.blocked_district(guarded)
                {
                    // A foreign, non-hostile defense cannot be removed by
                    // projecting an attack. Keep the original wait decision.
                    retry |= 1 << dir;
                    continue;
                } else if let Some(raw) = cached
                    && guarded.is_none()
                    && flags.empty()
                    && !hidden_defender
                    && !slowed(to)
                {
                    retry |= 1 << dir;
                    if q.profile
                        .lead
                        .denied_by(flags.closed(), q.nav.map.site(to).owner)
                    {
                        continue;
                    }
                    let Some(step) = cached_shore(
                        q,
                        departure,
                        to,
                        from,
                        tile,
                        node.parent == NONE,
                        Mp::from_q8(raw.into()),
                        limit,
                    ) else {
                        continue;
                    };
                    step
                } else if flat_fog
                    && !known
                    && dir < 6
                    && !flags.explored()
                    && flags.empty()
                    && !slowed(to)
                {
                    // The unknown step costs one MP on either departure. A wait
                    // pays the unused balance too and cannot avoid stacking or
                    // control here. Keep its pop and the normal settlement test.
                    retry |= SETTLE_ONLY;
                    no_refill = node.no_refill;
                    let water =
                        departure.embarked || q.profile.lead.domain == c6_rules::Domain::Sea;
                    let Some(step) = cached_arrival(
                        q,
                        departure,
                        to,
                        water,
                        node.parent == NONE,
                        Mp::ONE,
                        limit,
                    ) else {
                        continue;
                    };
                    step
                } else {
                    let mut edge = q.nav.edge_tiles(p, from, tile, to, dir, check_shore);
                    edge.guarded = guarded;
                    if hidden_defender {
                        edge.occupants.embarked_layers |=
                            mode.state.rules().unit(mode.u.kind).layer_mask();
                    }
                    if mode.policy.knowledge != Knowledge::Observed {
                        // CalculateMovementPoints prices the real board if either
                        // end is explored. Deeper steps retain the domain of the
                        // first one (Standard 17434, 30016 and 32891).
                        match (revealed, known) {
                            (false, true) => {
                                // Price a return to explored terrain from the actual
                                // shore. The first unknown step may have been land
                                // even when the last one was water (Windows 53, 490015).
                                edge.from = q.nav.beyond(p);
                                // The direction of a portal crossing uses the real
                                // departure river, even beyond the revealed frontier.
                                if dir == 6 {
                                    edge.portal_river = edge.from.portal_river(q.geom, p, to);
                                }
                                if q.profile.lead.domain == c6_rules::Domain::Land {
                                    departure.embarked = edge.from.water() && !edge.from.land();
                                    if departure.embarked
                                        && !tile.water()
                                        && !q.profile.can_land_from_frontier(tile, dir)
                                    {
                                        continue;
                                    }
                                }
                            }
                            (true, false) if !q.profile.naval_lead() => {
                                // PathValid checks crossings only into revealed
                                // terrain, including landings (Windows 56, 871989).
                                edge.from = edge.from.without_cliffs();
                                let live = q.nav.beyond(to);
                                if !live.water() || q.profile.lead.can_embark {
                                    // A solo ship projects across unexplored land,
                                    // but has no land moves on the next refill.
                                    no_refill = !live.water()
                                        && q.profile.lead.domain == c6_rules::Domain::Sea;
                                    edge.to = live.across_frontier(q.profile.lead.domain);
                                } else {
                                    // A ship does not embark. Unknown ocean uses
                                    // the sea refill (Windows 53, 574320).
                                    no_refill = q.profile.lead.domain == c6_rules::Domain::Land;
                                }
                            }
                            (false, false) => {
                                no_refill = node.no_refill;
                                let domain = if departure.embarked {
                                    c6_rules::Domain::Sea
                                } else {
                                    q.profile.lead.domain
                                };
                                edge.from = TileNav::unexplored(domain);
                                edge.to = edge.from;
                            }
                            _ => {}
                        }
                    }
                    retry |= 1 << dir;
                    let Some(step) = q.ordered_step::<SOLO>(
                        mode,
                        departure,
                        node.parent == NONE,
                        to,
                        edge,
                        limit,
                        slowed(to),
                    ) else {
                        continue;
                    };
                    step
                };
                // The first unseen tile fixes the domain for deeper fog.
                // Crossing the frontier still spends the current balance.
                if no_refill && departure.remaining.is_zero() {
                    at.remaining = Mp::ZERO;
                }
                if planning {
                    if defended {
                        cost = cost + at.remaining;
                        at.remaining = Mp::ZERO;
                        at.exit_cost = Mp::ZERO;
                    }
                    s.visits.push(Visit {
                        at,
                        parent: p,
                        first: slot.0 != s.generation,
                        defended,
                    });
                    if dominated {
                        continue;
                    }
                }
                // PathValid checks visibility of the plot, then counts
                // peaceful occupants even if the unit itself is concealed.
                // A submerged submarine can prevent an overnight stop.
                if at.can_stop
                    && !planning
                    && !mode.policy.ignore_stacking
                    && (at.turn == 0 || !mode.policy.ignore_future)
                    && flags.visible()
                    && tile.water()
                    && mode.state.has_any_unit(to)
                    && mode.stacked(q.profile.formations, to)
                {
                    at.can_stop = false;
                }
                if to == goal && !at.can_stop {
                    // Standard 206994. A settler blocks a builder's
                    // arrival this turn. The search ends here instead
                    // of detouring to use the future-stack exemption.
                    return false;
                }
                // PathValid aborts the search on a full destination before
                // checking influence. Danger alone only rejects this edge.
                if q.exposed(departure, to, tile.water()) {
                    continue;
                }
                if PROBE && (slot.0 == s.generation || !at.can_stop) {
                    continue;
                }
                let score = if PROBE {
                    q.goal.map_or(0, |g| q.geom.distance(to, g))
                } else {
                    add(node.known, score_step(q, mode, at, cost, flags, masked))
                };
                (at, score, no_refill)
            };
            let child = Node {
                at,
                parent: id,
                known: score,
                total: score,
                no_refill,
                retry: u8::MAX,
            };
            if slot.0 == s.generation {
                if score >= *best {
                    continue;
                }
                queue.improve(slot.1, child);
            } else {
                let wait = !PROBE
                    && (!planning || mode.policy.exploring())
                    && !at.remaining.is_zero()
                    && to != goal;
                *slot = (s.generation, queue.push(child, wait));
            }
            *best = score;
            // Every future approach starts at or above the next total.
            // Once even a minimum-price final edge would tie or lose,
            // this path is settled. A conflicting stack could still end
            // the search in failure, even on a more expensive approach.
            if SOLO
                && !PROBE
                && !planning
                && mode.ring.is_none()
                && to == goal
                && known
                && !q.nav.conflict(&q.profile, to)
            {
                finish_at = score.saturating_sub(minimum_goal_entry(q, mode, to));
                goal_id = slot.1;
            }
        }
        if SOLO && retry != u8::MAX {
            queue.nodes[id as usize].retry = retry;
        }
    }
    planning
}

#[cfg(test)]
mod tests;
