//! Formation MoveTo uses weighted edge scores and a null heuristic.
//! Continuing immediately and ending the activation voluntarily share
//! a priority but have different known costs.
use super::*;
use c6_core::BitSet;

#[derive(Clone, Copy)]
pub(super) struct Mode<'a> {
    pub owner: c6_core::PlayerId,
    pub revealed: &'a BitSet,
    pub frontier_terrain: Option<&'a GameState>,
    pub live_stacks: Option<(&'a CompiledRules, &'a GameState, &'a SimRuntime)>,
    pub known_only: bool,
    pub issued_move: bool,
    pub patrol: Option<(&'a CompiledRules, &'a GameState)>,
    pub explore: bool,
    pub avoid_hostile: bool,
    pub prefer_land: bool,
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
    open: Vec<u32>,
}

impl Queue {
    fn push(&mut self, mut node: Node) -> u32 {
        let id = self.nodes.len() as u32;
        node.open = true;
        let key = node.key();
        self.nodes.push(node);
        let i =
            crate::movement::queue::insertion(&self.open, key, |&j| self.nodes[j as usize].key());
        self.open.insert(i, id);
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
        let i = self.open.iter().position(|&n| n == id).unwrap();
        crate::movement::queue::decrease(&mut self.open, i, node.total, |&n| {
            self.nodes[n as usize].total
        });
    }
    fn pop(&mut self) -> Option<(u32, Node)> {
        let id = self.open.pop()?;
        let node = &mut self.nodes[id as usize];
        node.open = false;
        Some((id, *node))
    }
}

fn edge_score(q: &Query<'_>, mode: Mode<'_>, at: Arrival, cost: Mp) -> u32 {
    let p = at.plot;
    let known = mode.revealed.contains(p.index());
    let tile = q.nav.tile(p);
    let mut extras = if known || mode.explore { 2 } else { 3 };
    if at.remaining.is_zero() {
        extras += 4;
        if known {
            if mode.explore && !tile.hills() {
                extras += 300;
            }
            // PathCost checks ownership, even inside allied territory.
            if q.nav.owner(p) != Some(mode.owner) {
                extras += 3;
            }
            // Standard seed 43, event 25060. A peaceful foreign warrior
            // in fog adds the same stop penalty as one in sight. This is
            // only a cost check, never a source of hostile control or sight.
            if !q.planning()
                && (q.nav.conflict(&q.profile, p)
                    || mode.live_stacks.is_some_and(|(r, state, rt)| {
                        let mut occupants = crate::movement::profile::Occupants::default();
                        for u in rt.units_at(p).filter_map(|id| state.units().get(id)) {
                            occupants.add(
                                r.unit(u.kind),
                                u.owner == mode.owner,
                                state.is_at_war(mode.owner, u.owner),
                                false,
                            );
                        }
                        occupants.conflict(q.profile.formations)
                    }))
            {
                extras += 1_000_000;
            }
        }
    }
    if mode.explore {
        let unseen = q
            .geom
            .neighbors_raw(p)
            .into_iter()
            .filter(|n| n.is_some() && !mode.revealed.contains(n.index()))
            .count() as u32;
        extras += 10 * (7 - unseen - u32::from(!known));
    }
    if known && tile.water() && mode.prefer_land {
        extras += 1000;
    }
    cost.q8().saturating_mul(1000).saturating_add(extras * 256)
}

fn add(cost: u32, extra: u32) -> u32 {
    cost.saturating_add(extra).min(i32::MAX as u32)
}

pub(super) fn walk(q: &Query<'_>, s: &mut PathScratch, origin: Arrival, mode: Mode<'_>) -> bool {
    s.reset(q.geom.plot_count(), None, Mp::ZERO);
    let queue = &mut s.ordered;
    queue.nodes.clear();
    queue.open.clear();
    let planning = q.planning();
    #[cfg(feature = "native-replay")]
    let inspect = q.goal.is_some_and(|goal| {
        std::env::var("C6_SEARCH")
            .is_ok_and(|v| v == format!("{},{}", origin.plot.index(), goal.index()))
    });
    #[cfg(feature = "native-replay")]
    if inspect {
        eprintln!(
            "search {:?} {:?} future={}",
            origin.plot,
            q.goal,
            q.projection.is_some()
        );
    }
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
        if planning && mode.explore && node.known != node.total {
            continue;
        }
        let p = node.at.plot;
        if Some(p) == q.goal && node.at.can_stop {
            let mut end = node;
            while end.parent != NONE {
                s.results.push(end.at);
                end = queue.nodes[end.parent as usize];
            }
            s.results.reverse();
            #[cfg(feature = "native-replay")]
            if inspect {
                eprintln!(
                    "route {:?}",
                    s.results
                        .iter()
                        .map(|p| (p.plot.index(), p.turn + 1, p.remaining.q8()))
                        .collect::<Vec<_>>()
                );
            }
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
            if node.parent != NONE && q.nav.edge(p, p, 0).occupants.defender(q.profile.formations) {
                continue;
            }
        }
        // Flags 0x115 and 0x9001 reject expansion *from* an unrevealed
        // position. The position itself still participates in the list.
        if mode.known_only && !mode.revealed.contains(p.index()) {
            continue;
        }
        let controlled = planning
            && node.parent != NONE
            && q.nav.in_control_zone(&q.profile, p, origin.embarked);
        let from = q.nav.tile(p);
        if node.parent != NONE && from.no_transit() || mode.avoid_hostile && q.nav.hostile(p) {
            continue;
        }
        for (dir, to) in q
            .geom
            .neighbors_raw(p)
            .into_iter()
            .enumerate()
            .chain(q.nav.portals(p).iter().map(|&p| (6, p)))
        {
            if to.is_none() || to == origin.plot {
                continue;
            }
            let slot = &mut s.heads[to.index() * 2];
            // AddReachablePosition checks placement even at the frontier.
            // Preserve the observed occupancy and control masks.
            let tile = match mode.patrol {
                Some((rules, state)) if !mode.revealed.contains(to.index()) => {
                    TileNav::live(rules, state, to)
                }
                _ => q.nav.tile(to),
            };
            // A ranged unit cannot project a future attack into a hostile
            // city (Standard 44, 131934 and 45, 204042) or an encampment
            // (43, 215626) in fog, even as part of an escort.
            // The same search admits an unexplored city as a frontier node.
            if (mode.known_only || mode.issued_move)
                && mode.revealed.contains(to.index())
                && q.profile.moving_members().any(|m| m.ranged_dominant)
                && mode.live_stacks.is_some_and(|(rules, state, _)| {
                    super::super::zoc::Site::live(rules, state, to)
                        .guarded(mode.owner, |host| state.is_at_war(mode.owner, host))
                        == Some(true)
                })
            {
                continue;
            }
            if q.blocked_by_fire(tile, to) {
                continue;
            }
            let mut edge = q.nav.edge_tiles(p, from, tile, to, dir);
            // A remembered hostile city in fog can be an intermediate
            // step for both exploration (Standard 55583) and an ordinary
            // move (69854). Live placement still requires legal entry.
            if q.goal.is_some()
                && q.goal != Some(to)
                && !planning
                && edge.guarded == Some(true)
                && q.projection
                    .is_some_and(|v| !v.visible.contains(to.index()))
            {
                edge.guarded = None;
            }
            let defended = planning
                && (edge.guarded == Some(true) || edge.occupants.defender(q.profile.formations));
            if controlled && !defended {
                continue;
            }
            // The first step out of explored territory prices the actual
            // terrain. Deeper steps retain its domain until returning to
            // explored terrain (Standard 17434, 30016 and 32891).
            // On re-entering explored ground, the destination's known
            // river edge supplies the crossing (Standard seed 45, 58378).
            if mode.frontier_terrain.is_some()
                && !mode.revealed.contains(p.index())
                && mode.revealed.contains(to.index())
                && dir < 6
                && tile.river((dir + 3) % 6)
            {
                edge.from = from.with_river(dir);
            }
            let mut water_stop = false;
            if let Some(state) = mode.frontier_terrain
                && !q.profile.naval_lead()
            {
                if mode.revealed.contains(to.index()) {
                    // PathValid checks a landing on revealed ground even
                    // when the preceding coast was unexplored (Standard
                    // seed 46, 109868). The public preview keeps its
                    // assumed domain for the unexplored step.
                    if !mode.revealed.contains(p.index())
                        && !tile.water()
                        && dir < 6
                        && state.board().terrain(p).is_water()
                        && !q.profile.can_land_from_frontier(tile, dir)
                    {
                        continue;
                    }
                    // Issued movement prices a cleared forest in fog at
                    // its current cost (Standard seed 46, 94097). A road
                    // laid since the last sighting also changes the edge
                    // price at both ends (Standard seed 42, 144661),
                    // as does a new city bridging a river (44, 207878).
                    if q.projection
                        .is_some_and(|v| !v.visible.contains(to.index()))
                    {
                        // A border can expand over previously unclaimed tiles
                        // in fog. The issued order checks current access even
                        // before it reaches sight range (Standard 46, 141407).
                        edge.owner = state.board().owner(to);
                        edge.closed = !q.nav.allows_owner(edge.owner);
                        edge.to = tile
                            .with_live_roughness(state, to)
                            .with_live_route_and_city(state, to);
                        // An issued exploration route avoids new peaceful
                        // foreign cities even with open borders (Standard
                        // 42, 382963). Keep the usual hostile-city exception.
                        if mode.explore
                            && edge.to.city()
                            && edge.owner.is_some_and(|owner| {
                                owner != mode.owner && !state.is_at_war(mode.owner, owner)
                            })
                        {
                            edge.guarded = Some(false);
                        }
                    }
                    if mode.revealed.contains(p.index())
                        && q.projection.is_some_and(|v| !v.visible.contains(p.index()))
                    {
                        edge.from = edge.from.with_live_route_and_city(state, p);
                    }
                } else if !mode.revealed.contains(p.index()) {
                    water_stop = node.water_stop;
                } else if state.board().terrain(to).is_water() {
                    // Standard 45, 236361. A builder pays embarkation on
                    // the first unknown coast. The order checks the
                    // crossing without using depth or features.
                    if q.profile.lead.can_embark {
                        edge.to = TileNav::unexplored(c6_rules::Domain::Sea);
                    } else {
                        water_stop = true;
                    }
                } else {
                    // Standard 44, 287455. The issued move follows a road
                    // into unexplored rainforest. The preview and deeper
                    // unexplored edges still use the assumed terrain.
                    edge.to = tile
                        .with_live_roughness(state, to)
                        .with_live_route_and_city(state, to);
                }
            }
            let mut blocked_goal = false;
            q.traverse::<false, false, true>(
                node.at,
                node.parent == NONE,
                to,
                edge,
                |mut at, mut cost| {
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
                    }
                    if Some(to) == q.goal && !at.can_stop {
                        // Standard 206994. A settler blocks a builder's
                        // arrival this turn. The search ends here instead
                        // of detouring to use the future-stack exemption.
                        blocked_goal = true;
                        return;
                    }
                    let known = add(node.known, edge_score(q, mode, at, cost));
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
                        return;
                    }
                    #[cfg(feature = "native-replay")]
                    if inspect {
                        eprintln!(
                            "add {} {} {} {} {}",
                            at.plot.index(),
                            at.turn + 1,
                            child.at.remaining.q8(),
                            child.known,
                            child.total
                        );
                    }
                    *slot = (s.generation, queue.push(child));
                    if (!planning || mode.explore) && !at.remaining.is_zero() && Some(to) != q.goal
                    {
                        let mut partial = child;
                        partial.known = add(known, at.remaining.q8().saturating_mul(1000));
                        partial.at.remaining = Mp::ZERO;
                        #[cfg(feature = "native-replay")]
                        if inspect {
                            eprintln!(
                                "add {} {} {} {} {}",
                                at.plot.index(),
                                at.turn + 1,
                                partial.at.remaining.q8(),
                                partial.known,
                                partial.total
                            );
                        }
                        queue.push(partial);
                    }
                },
            );
            if blocked_goal {
                return false;
            }
        }
    }
    planning
}
