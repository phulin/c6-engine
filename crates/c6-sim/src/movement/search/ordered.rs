//! Formation MoveTo uses weighted edge scores and a null heuristic.
//! Continuing immediately and ending the activation voluntarily share
//! a priority but have different known costs.
use super::*;
impl Projection<'_> {
    fn stacked(&self, mask: u16, p: PlotId) -> bool {
        let mut occupants = crate::movement::profile::Occupants::default();
        for u in self
            .state
            .units_at(p)
            .filter_map(|id| self.state.units().get(id))
        {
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
    open: bool,
    water_stop: bool,
}
impl Node {
    fn key(self) -> (u32, u32) {
        (self.total, self.known)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Queue {
    nodes: Vec<Node>,
    // Most expensive first so removal at the head is constant time.
    // Keep the binary-search key beside the node index. Only tied
    // scores need to consult the full path record.
    pub(super) open: Vec<(u32, u32)>,
}

impl Queue {
    fn push(&mut self, mut node: Node) -> u32 {
        let id = self.nodes.len() as u32;
        node.open = true;
        let key = node.key();
        self.nodes.push(node);
        let i = crate::movement::queue::insertion(&self.open, key, |&(total, j)| {
            (total, self.nodes[j as usize].known)
        });
        self.open.insert(i, (node.total, id));
        id
    }

    fn improve(&mut self, id: u32, mut node: Node) {
        let old = self.nodes[id as usize];
        node.open = old.open;
        // Decrease-key changes the approach, but children keep the
        // domain cached when this plot was first added (Standard 30016).
        node.water_stop = old.water_stop;
        self.nodes[id as usize] = node;
        if !old.open {
            return;
        }
        // Decrease-key moves only past strictly larger totals.
        let first = self.open.partition_point(|&(total, _)| total > old.total);
        let i = first
            + self.open[first..]
                .iter()
                .position(|&(_, n)| n == id)
                .unwrap();
        self.open[i].0 = node.total;
        crate::movement::queue::decrease(&mut self.open, i, node.total, |entry| entry.0);
    }
    fn pop(&mut self) -> Option<(u32, Node)> {
        let (_, id) = self.open.pop()?;
        let node = &mut self.nodes[id as usize];
        node.open = false;
        Some((id, *node))
    }
}

const BASE: u32 = 2 * 256;
const WATER_PENALTY: u32 = 1000;
const PRICE_SCALE: u32 = 1000;

pub(super) fn edge_score(q: &Query<'_>, mode: &Projection<'_>, at: Arrival, cost: Mp) -> u32 {
    let p = at.plot;
    let known = mode.revealed.contains(p.index());
    let tile = q.nav.tile(p);
    let mut extras = u32::from(!known && !mode.policy.exploring());
    if at.remaining.is_zero() {
        extras += 4;
        if known {
            if mode.policy.exploring() && !tile.hills() {
                extras += 300;
            }
            // PathCost checks ownership, even inside allied territory.
            if q.nav.owner(p) != Some(mode.u.owner) {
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
        let unseen = q
            .geom
            .neighbors_raw(p)
            .into_iter()
            .filter(|n| n.is_some() && !mode.revealed.contains(n.index()))
            .count() as u32;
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
    s.reset(q.geom.plot_count(), None, Mp::ZERO);
    let queue = &mut s.ordered;
    queue.nodes.clear();
    queue.open.clear();
    let planning = q.planning();
    s.visits.clear();
    if planning {
        s.visits.push(Visit {
            at: origin,
            parent: origin.plot,
            first: true,
            defended: false,
        });
    }
    queue.push(Node {
        at: origin,
        parent: NONE,
        total: 0,
        known: 0,
        open: true,
        water_stop: false,
    });
    while let Some((id, node)) = queue.pop() {
        // A voluntary stop has no children in a one-turn scout flood.
        // It still participates in the open-list ordering of equal costs.
        // PlotsOnly publishes each position once, at the full node.
        if planning && mode.policy.exploring() && node.known != node.total {
            continue;
        }
        let p = node.at.plot;
        if node.at.can_stop
            && (Some(p) == q.goal
                || mode.ring.is_some_and(|(center, range)| {
                    mode.revealed.contains(p.index())
                        && q.geom.distance(p, center) == range
                        && q.nav.passable(&q.profile, p)
                }))
        {
            let mut end = node;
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
            if node.parent != NONE && q.nav.edge(p, p, 0).occupants.defender(q.profile.formations) {
                continue;
            }
        }
        // Flags 0x115 and 0x9001 reject expansion *from* an unrevealed
        // position. The position itself still participates in the list.
        if mode.policy.known_only() && !mode.revealed.contains(p.index()) {
            continue;
        }
        let controlled = planning
            && node.parent != NONE
            && q.nav.in_control_zone(&q.profile, p, origin.embarked);
        let from = q.nav.tile(p);
        if node.parent != NONE && from.no_transit()
            // PathValid flag 0x2 tests the actual owner of the parent,
            // including territory beyond the revealed frontier.
            || mode.policy.avoid_hostile && mode.state.board().owner(p)
                .is_some_and(|id| mode.state.is_at_war(mode.u.owner, id))
            || mode.policy.exploration == Exploration::AvoidHostile && q.nav.hostile(p)
        {
            continue;
        }
        let neighbors = q.geom.neighbors_raw(p);
        let revealed = mode.revealed.contains(p.index());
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
        let terrain = q.costs.filter(|_| SOLO && revealed && q.nav.explored(p));
        let base = node.known + BASE;
        let cheapest = base + floor.q8() * PRICE_SCALE;
        // PathNodeExtraChildrenCount enumerates the live portal
        // links even beyond the frontier (Windows 56, 1430863).
        let exits = q.nav.map.exits(p);
        for index in 0..6 + exits.len() {
            let (dir, to) = if index < 6 {
                (index, neighbors[index])
            } else {
                let to = exits[index - 6];
                if mode.policy.knowledge == Knowledge::Observed
                    && (!revealed || !mode.revealed.contains(to.index()))
                {
                    continue;
                }
                (6, to)
            };
            if to.is_none() || to == origin.plot {
                continue;
            }
            let slot = &mut s.heads[to.index() * 2];
            let known = mode.revealed.contains(to.index());
            // Still check blocked goals and record every legal approach for planning.
            let mut limit = Mp::MAX;
            let mut dominated = false;
            if !PROBE && slot.0 == s.generation {
                let prior = queue.nodes[slot.1 as usize].known;
                dominated = prior <= cheapest;
                if !planning && q.goal != Some(to) {
                    if dominated {
                        continue;
                    }
                    // Only a strict improvement can replace this arrival.
                    let mut budget = prior - base - 1;
                    if known && mode.prefer_land && q.nav.tile(to).water() {
                        if budget < WATER_PENALTY * 256 {
                            continue;
                        }
                        budget -= WATER_PENALTY * 256;
                    }
                    limit = Mp::from_q8(budget / PRICE_SCALE);
                    if limit < floor {
                        continue;
                    }
                    // Occupancy cannot discount known terrain. A fresh
                    // move may pay just the balance, or one MP on refill.
                    if limit < Mp::ONE
                        && (node.at.remaining.is_zero() || limit < node.at.remaining)
                        && known
                        && dir < 6
                        && let Some(costs) = terrain
                        && q.nav.explored(to)
                    {
                        let price = costs[p.index()][dir];
                        if price != u16::MAX && u32::from(price) > limit.q8() {
                            continue;
                        }
                    }
                }
            }
            // AddReachablePosition checks placement even at the frontier.
            // Preserve the observed occupancy and control masks.
            let tile = if mode.policy.exploration == Exploration::CampPatrol && !known {
                q.nav.beyond(to)
            } else {
                q.nav.tile(to)
            };
            if q.blocked_by_fire(tile, to) {
                continue;
            }
            let mut edge = q.nav.edge_tiles(p, from, tile, to, dir, check_shore);
            // Placement checks embarked defenders even through fog on a
            // revealed water tile. Keep their other effects out of sight.
            if known
                && !mode.visible.contains(to.index())
                && tile.water()
                && mode.u.embarked
                && embarked_defender(mode.state, mode.u, to)
            {
                edge.occupants.embarked_layers |= mode.state.rules().unit(mode.u.kind).layer_mask();
            }
            // PathValid blocks at a hostile city or defender only in sight.
            // One in fog can be an intermediate step (Standard 55583 and
            // 69854), but not for a ranged unit, which IsValidLocation
            // rejects anywhere explored (Standard 44, 131934 and 45, 204042),
            // even at an encampment (43, 215626) or as part of an escort.
            if !planning
                && edge.guarded == Some(true)
                && q.projection
                    .is_some_and(|v| !v.visible.contains(to.index()))
            {
                if q.profile.moving_members().any(|m| m.ranged_dominant) {
                    continue;
                }
                if q.goal != Some(to) {
                    edge.guarded = None;
                }
            }
            let defended = planning
                && (edge.guarded == Some(true) || edge.occupants.defender(q.profile.formations));
            if controlled && !defended {
                continue;
            }
            let mut departure = node.at;
            let mut water_stop = false;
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
                        if !live.water() {
                            // Standard 44, 287455. A road into unexplored
                            // rainforest.
                            edge.to = live.across_frontier(q.profile.lead.domain);
                        } else if q.profile.lead.can_embark {
                            // Standard 45, 236361. A builder pays embarkation
                            // on the first unknown coast, whatever its depth.
                            // PathValid only checks CanEmbarkTo for a
                            // revealed child (Windows 56, 519863).
                            edge.to = TileNav::unexplored(c6_rules::Domain::Sea);
                        } else {
                            // A ship does not embark. Unknown ocean uses
                            // the sea refill (Windows 53, 574320).
                            water_stop = q.profile.lead.domain == c6_rules::Domain::Land;
                        }
                    }
                    (false, false) => {
                        water_stop = node.water_stop;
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
            let Some((mut at, mut cost)) =
                q.ordered_step::<SOLO>(mode, departure, node.parent == NONE, to, edge, limit)
            else {
                continue;
            };
            if water_stop {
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
            if Some(to) == q.goal && !at.can_stop {
                // Standard 206994. A settler blocks a builder's
                // arrival this turn. The search ends here instead
                // of detouring to use the future-stack exemption.
                return false;
            }
            if PROBE && (slot.0 == s.generation || !at.can_stop) {
                continue;
            }
            let known = if PROBE {
                q.goal.map_or(0, |g| q.geom.distance(to, g))
            } else {
                add(node.known, edge_score(q, mode, at, cost))
            };
            let child = Node {
                at,
                parent: id,
                known,
                total: known,
                open: true,
                water_stop,
            };
            if slot.0 == s.generation {
                let prior = queue.nodes[slot.1 as usize];
                if known < prior.known {
                    queue.improve(slot.1, child);
                }
                continue;
            }
            *slot = (s.generation, queue.push(child));
            if !PROBE
                && (!planning || mode.policy.exploring())
                && !at.remaining.is_zero()
                && Some(to) != q.goal
            {
                let mut partial = child;
                partial.known = add(known, at.remaining.q8().saturating_mul(PRICE_SCALE));
                partial.at.remaining = Mp::ZERO;
                queue.push(partial);
            }
        }
    }
    planning
}
