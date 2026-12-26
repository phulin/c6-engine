//! The game rolls HiddenUntilPrereqComplete nodes once, in definition order.
use c6_core::BitMask128;
use c6_rules::{CompiledRules, Era};
use c6_state::{
    WorldMut,
    research::{Node, Research},
};

struct Entry {
    index: usize,
    order: u16,
    base: i32,
    random_costs: Option<[i32; 2]>,
    random_prereqs: bool,
}

pub fn initialize(r: &CompiledRules, w: &mut WorldMut<'_>) {
    if w.state().research().is_some() {
        return;
    }
    // XP2 initializes Culture before Techs. The Great Person timeline is drawn later.
    let civics = build(
        r.civics
            .iter()
            .map(|d| Entry {
                index: d.kind.index(),
                order: d.collection_index,
                base: d.cost,
                random_costs: d.random_costs,
                random_prereqs: d.era == Era::Future,
            })
            .collect(),
        5,
        |n| w.gameplay_rng().below(n),
    );
    let techs = build(
        r.techs
            .iter()
            .map(|d| Entry {
                index: d.kind.index(),
                order: d.collection_index,
                base: d.cost,
                random_costs: d.random_costs,
                random_prereqs: d.era == Era::Future,
            })
            .collect(),
        6,
        |n| w.gameplay_rng().below(n),
    );
    w.set_research(Research { techs, civics });
}

fn build(
    mut entries: Vec<Entry>,
    max_nodes: usize,
    mut below: impl FnMut(u32) -> u32,
) -> Vec<Node> {
    entries.sort_unstable_by_key(|d| d.order);
    let mut columns: Vec<(i32, Vec<Entry>)> = Vec::new();
    for entry in entries {
        let mut cost = entry.base;
        if let Some(options) = entry.random_costs {
            // XP2 closes a column only after its size exceeds this threshold.
            let candidates: Vec<_> = options
                .into_iter()
                .filter(|cost| {
                    columns
                        .iter()
                        .find(|(n, _)| n == cost)
                        .is_none_or(|(_, v)| v.len() <= max_nodes)
                })
                .collect();
            if !candidates.is_empty() {
                cost = candidates[below(candidates.len() as u32) as usize];
            }
        }
        if let Some((_, v)) = columns.iter_mut().find(|(n, _)| *n == cost) {
            v.push(entry);
        } else {
            columns.push((cost, vec![entry]));
        }
    }
    columns.sort_unstable_by_key(|c| c.0);
    let mut out = vec![];
    for pair in columns.windows(2) {
        let prev = &pair[0].1;
        let (cost, column) = &pair[1];
        if !column.iter().any(|d| d.random_prereqs) {
            continue;
        }
        let mut weights = vec![100; prev.len()];
        for d in column.iter().filter(|d| d.random_prereqs) {
            let n = below(prev.len().div_ceil(column.len()) as u32) + 1;
            let mut prereqs = BitMask128::EMPTY;
            for _ in 0..n {
                let mut roll = below(weights.iter().sum());
                for (i, w) in weights.iter_mut().enumerate() {
                    if roll < *w {
                        prereqs.insert(prev[i].index);
                        // Shared across the entire column. Drawing the same node again is possible.
                        *w = 1;
                        break;
                    }
                    roll -= *w;
                }
            }
            out.push(Node {
                index: d.index as u16,
                cost: *cost,
                prereqs,
            });
        }
    }
    out
}
