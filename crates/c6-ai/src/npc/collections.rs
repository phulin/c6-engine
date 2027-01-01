//! CultureAi_GreatWorks runs one assignment pass in venue order. Requests
//! describe moves in the resulting order, including intermediate swaps.
use c6_rules::works::{Collection, Object};
use c6_sim::{
    progression::works::Order,
    state::works::{Slot, Venue, Work},
};
use c6_view::PlayerView;

struct Host {
    collection: Collection,
    first: Slot,
    capacity: usize,
    empty: Vec<Slot>,
}
struct Piece {
    work: Work,
    host: usize,
    assigned: i32,
    goal: Option<usize>,
}
impl Piece {
    fn art(&self) -> Option<c6_rules::works::Artwork> {
        match self.work.authorship?.id.object()? {
            Object::Art(a) => Some(a),
            _ => None,
        }
    }
    fn same_object(&self, b: &Self) -> bool {
        self.work.kind == b.work.kind && self.art() == b.art()
    }
    fn combines(&self, b: &Self) -> bool {
        self.same_object(b)
            || self.work.authorship.is_some() && b.work.authorship.is_some()
            || self.work.artifact.is_some() && b.work.artifact.is_some()
    }
    fn duplicate(&self, b: &Self) -> bool {
        matches!((self.work.authorship,b.work.authorship),(Some(a),Some(b)) if a.id.person==b.id.person)
            || matches!((self.work.artifact,b.work.artifact),(Some(a),Some(b)) if a.origin==b.origin)
    }
}

struct Group {
    ids: Vec<usize>,
    base: i32,
    themed: bool,
    duplicates: i32,
    goal: Option<usize>,
}
impl Group {
    fn new(p: &[Piece], ids: Vec<usize>) -> Self {
        let first = &p[ids[0]];
        let duplicates = ids
            .iter()
            .filter(|&&i| ids.iter().any(|&j| j != i && p[i].duplicate(&p[j])))
            .count() as i32;
        let themed = duplicates == 0
            && (first.work.authorship.is_some() && ids.iter().all(|&i| first.same_object(&p[i]))
                || first.work.artifact.is_some()
                    && ids.iter().all(|&i| {
                        p[i].work.artifact.map(|a| a.kind / 5)
                            == first.work.artifact.map(|a| a.kind / 5)
                    }));
        let (y, t) = first
            .work
            .kind
            .base_output(first.work.authorship.map(|a| a.id));
        Self {
            ids,
            base: super::value::normalize(y) / 256 + t,
            themed,
            duplicates,
            goal: None,
        }
    }
    fn profit(&self, p: &[Piece], h: &Host, j: usize) -> i32 {
        if self.ids.iter().any(|&i| {
            !h.collection
                .accepts(h.first.index, p[i].work.kind, p[i].art())
        }) {
            return -1000;
        }
        let n = self.ids.len() as i32;
        let mut score = n - 1 + i32::from(self.ids.iter().all(|&i| p[i].host == j)) + self.base * n;
        if h.museum() {
            if self.themed && n == 3 {
                score += self.base * 3;
            } else {
                score += (2 - self.base) * self.duplicates;
            }
        }
        score - self.ids.iter().map(|&i| p[i].assigned).sum::<i32>()
    }
}
impl Host {
    fn museum(&self) -> bool {
        matches!(
            self.first.venue,
            Venue::Building(
                c6_core::BuildingKind::MuseumArt | c6_core::BuildingKind::MuseumArtifact
            )
        )
    }
}
fn assign(hosts: &[Host], p: &mut [Piece]) {
    let mut groups: Vec<_> = (0..p.len()).map(|i| Group::new(p, vec![i])).collect();
    for i in 0..p.len() {
        for j in i + 1..p.len() {
            if !p[i].combines(&p[j]) {
                continue;
            }
            groups.push(Group::new(p, vec![i, j]));
            for k in j + 1..p.len() {
                if p[i].combines(&p[k]) {
                    groups.push(Group::new(p, vec![i, j, k]));
                }
            }
        }
    }
    for (j, h) in hosts.iter().enumerate() {
        // Bounded knapsack. A tie keeps the earlier combination.
        let mut best = vec![(0, Vec::new()); h.capacity + 1];
        for (index, g) in groups.iter().enumerate() {
            let gain = g.profit(p, h, j) - g.goal.map_or(0, |old| g.profit(p, &hosts[old], old));
            let weight = g.ids.len();
            for space in (weight..=h.capacity).rev() {
                let score = best[space - weight].0 + gain;
                if score > best[space].0 {
                    let mut next = best[space - weight].1.clone();
                    next.push(index);
                    best[space] = (score, next);
                }
            }
        }
        for &index in &best[h.capacity].1 {
            let g = &mut groups[index];
            g.goal = Some(j);
            // generalized_assignment clears the index returned by assign (zero).
            for (pos, &i) in g.ids.iter().enumerate() {
                p[i].assigned += if g.ids.len() == 3 && g.themed {
                    if h.museum() { 3 * g.base } else { 0 }
                } else if g.duplicates > 0 {
                    if g.ids[..pos].iter().any(|&k| p[i].duplicate(&p[k])) {
                        2 - g.base
                    } else {
                        0
                    }
                } else {
                    1
                };
            }
            groups[0].goal = None;
        }
    }
    for g in groups {
        if let Some(host) = g.goal {
            for i in g.ids {
                p[i].goal = Some(host);
            }
        }
    }
}
pub(super) fn plan(v: &PlayerView<'_>) -> Vec<Order> {
    if !v.owned_cities().any(|(_, c)| !c.works.is_empty()) {
        return vec![];
    }
    let mut hosts = Vec::new();
    let mut pieces = Vec::new();
    for slot in v.iter_work_slots() {
        let collection = match slot.venue {
            Venue::Building(k) => v.rules().building(k).collection,
            Venue::Wonder(k) => v.rules().wonder(k).collection,
        };
        if slot.index == 0
            || matches!(
                (collection, slot.index),
                (Collection::Stage, 1) | (Collection::Bibliotheque, 2 | 4)
            )
        {
            hosts.push(Host {
                collection,
                first: slot,
                capacity: 0,
                empty: Vec::new(),
            });
        }
        let host = hosts.len() - 1;
        hosts[host].capacity += 1;
        if let Some(&work) = v
            .own_city(slot.city)
            .unwrap()
            .works
            .iter()
            .find(|w| w.slot == slot)
        {
            pieces.push(Piece {
                host,
                work,
                assigned: 0,
                goal: None,
            });
        } else {
            hosts[host].empty.push(slot);
        }
    }
    assign(&hosts, &mut pieces);
    let mut orders = Vec::new();
    for i in 0..pieces.len() {
        let src = pieces[i].host;
        let Some(dest) = pieces[i].goal.filter(|&g| g != src) else {
            continue;
        };
        let from = pieces[i].work.slot;
        let to = if let Some(empty) = hosts[dest].empty.pop() {
            hosts[src].empty.push(from);
            empty
        } else if let Some(other) = pieces
            .iter_mut()
            .find(|w| w.host == dest && w.goal != Some(dest))
        {
            other.host = src;
            std::mem::replace(&mut other.work.slot, from)
        } else {
            continue;
        };
        pieces[i].work.slot = to;
        pieces[i].host = dest;
        orders.push(Order::Move { from, to });
    }
    orders.reverse();
    orders
}
