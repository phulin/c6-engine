//! Formation MoveTo uses weighted edge scores and a null heuristic.
//! Continuing immediately and ending the activation voluntarily share
//! a priority but have different known costs.
use super::*;
use c6_core::BitSet;

#[derive(Clone, Copy)]
pub(super) struct Mode<'a> {
    pub revealed: &'a BitSet,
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
}
impl Node {
    fn key(self) -> (u32, u32) {
        (self.total, self.known)
    }
}

#[derive(Default)]
struct Queue {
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
        let mut i = self.open.len();
        if let (Some(&tail), Some(&head)) = (self.open.first(), self.open.last()) {
            let front = self.nodes[head as usize];
            let back = self.nodes[tail as usize];
            // A search from the near end stops at the first equal key.
            // Equal distances start from the front.
            if key > back.key() {
                i = 0;
            } else if key >= front.key() {
                let from_tail =
                    (back.total.abs_diff(key.0) as f32) < (front.total.abs_diff(key.0) as f32);
                i = self.open.partition_point(|&j| {
                    let other = self.nodes[j as usize].key();
                    if from_tail { other > key } else { other >= key }
                });
            }
        }
        self.open.insert(i, id);
        id
    }

    fn improve(&mut self, id: u32, mut node: Node) {
        let old = self.nodes[id as usize];
        node.open = old.open;
        self.nodes[id as usize] = node;
        if !old.open {
            return;
        }
        // Decrease-key moves only past strictly larger totals.
        let i = self.open.iter().position(|&n| n == id).unwrap();
        let j = i
            + 1
            + self.open[i + 1..].partition_point(|&n| self.nodes[n as usize].total > node.total);
        self.open[i..j].rotate_left(1);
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
            if q.nav.territory(p) != 1 {
                extras += 3;
            }
            if q.nav.conflict(&q.profile, p) {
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
    let mut queue = Queue::default();
    queue.push(Node {
        at: origin,
        parent: NONE,
        total: 0,
        known: 0,
        open: true,
    });
    while let Some((id, node)) = queue.pop() {
        let p = node.at.plot;
        if Some(p) == q.goal && node.at.can_stop {
            let mut end = node;
            while end.parent != NONE {
                s.results.push(end.at);
                end = queue.nodes[end.parent as usize];
            }
            s.results.reverse();
            return true;
        }
        let from = q.nav.tile(p);
        if node.parent != NONE && from.no_transit() || mode.avoid_hostile && q.nav.territory(p) == 2
        {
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
            let edge = q.nav.edge_tiles(from, q.nav.tile(to), to, dir);
            q.traverse::<false, false, true>(node.at, node.parent == NONE, to, edge, |at, cost| {
                if Some(to) == q.goal && !at.can_stop {
                    return;
                }
                let known = add(node.known, edge_score(q, mode, at, cost));
                let child = Node {
                    at,
                    parent: id,
                    known,
                    total: known,
                    open: true,
                };
                if slot.0 == s.generation {
                    if known < queue.nodes[slot.1 as usize].known {
                        queue.improve(slot.1, child);
                    }
                    return;
                }
                *slot = (s.generation, queue.push(child));
                if at.can_stop && !at.remaining.is_zero() && Some(to) != q.goal {
                    let mut partial = child;
                    partial.known = add(known, at.remaining.q8().saturating_mul(1000));
                    partial.at.remaining = Mp::ZERO;
                    queue.push(partial);
                }
            });
        }
    }
    false
}
