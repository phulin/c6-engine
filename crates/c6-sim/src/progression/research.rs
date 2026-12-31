//! The game rolls HiddenUntilPrereqComplete nodes once, in definition order.
use crate::WorldMut;
use crate::state::research::{Node, Research};
use c6_core::BitMask128;
use c6_rules::{CompiledRules, Era};

struct Entry {
    index: usize,
    order: u16,
    base: i32,
    random_costs: Option<[i32; 2]>,
    random_prereqs: bool,
}

pub fn initialize(w: &mut WorldMut<'_>) {
    let r = w.rules();
    if w.state().research().is_some() {
        return;
    }
    let research = generate(r, |n| w.draw_gameplay(n));
    w.set_research(research);
}

fn generate(r: &CompiledRules, mut below: impl FnMut(u32) -> u32) -> Research {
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
        &mut below,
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
        below,
    );
    Research { techs, civics }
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
            let mut rolled = [u8::MAX; 7];
            for _ in 0..n {
                let mut roll = below(weights.iter().sum());
                for (i, w) in weights.iter_mut().enumerate() {
                    if roll < *w {
                        let next = prereqs.0.count_ones() as usize;
                        if prereqs.insert(prev[i].index) {
                            rolled[next] = prev[i].index as u8;
                        }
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
                rolled,
            });
        }
    }
    out
}

#[test]
fn duel_future_draws_match_linux_xp2_after_city_state_shuffles() {
    // All-DLC seed-one native replay. Each pair gives the bound and result,
    // including singleton draws and repeated choices from the same column.
    let civics = [
        (2, 1),
        (2, 1),
        (2, 0),
        (2, 1),
        (2, 0),
        (1, 0),
        (100, 6),
        (1, 0),
        (1, 0),
        (1, 0),
        (200, 13),
        (1, 0),
        (101, 91),
        (1, 0),
        (2, 1),
        (3, 2),
        (300, 179),
        (201, 199),
        (102, 12),
    ];
    let techs = [
        (2, 0),
        (2, 0),
        (2, 0),
        (2, 1),
        (2, 1),
        (2, 1),
        (1, 0),
        (300, 19),
        (1, 0),
        (201, 23),
        (1, 0),
        (102, 84),
        (1, 0),
        (300, 36),
        (1, 0),
        (201, 179),
        (1, 0),
        (102, 24),
        (3, 0),
        (300, 186),
        (1, 0),
        (100, 80),
    ];
    let mut rng = c6_core::StockRng::from_seed(1);
    for _ in 0..96 {
        rng.advance();
    }
    let mut expected = civics.into_iter().chain(techs);
    generate(c6_rules::stock_rules(), |bound| {
        let result = rng.below(bound);
        assert_eq!(
            Some((bound, result)),
            expected.next(),
            "draw {}",
            rng.call_count()
        );
        result
    });
    assert_eq!(expected.next(), None);
    assert_eq!((rng.call_count(), rng.seed()), (137, 3466080766));
}
