//! XP2 expands three prerequisite layers, deduplicating within each layer.
//! Include time left on unrelated current research as a separate delay.
use c6_core::{BitMask128, CivicKind, TechKind, Yields};
use c6_view::PlayerView;

pub(crate) struct Research {
    rates: Yields,
}
#[derive(Clone, Copy)]
struct Node {
    cost: i32,
    accumulated: i32,
    prereqs: BitMask128,
}

fn estimate(
    goal: usize,
    current: Option<usize>,
    known: BitMask128,
    rate: i32,
    read: impl Fn(usize) -> Option<Node>,
) -> (i32, usize) {
    if known.contains(goal) {
        return (0, goal);
    }
    let mut needed = vec![goal];
    let mut next = goal;
    let mut total = 0;
    let remaining = |node: Node| {
        if rate <= 0 {
            return -1;
        }
        let q8 = |n: i32| i64::from(n) * 256 / 100;
        let balance = q8(node.cost) - q8(node.accumulated);
        ((balance.max(0) + q8(rate) - 1) / q8(rate)).max(1) as i32
    };
    for _ in 0..3 {
        let mut layer = Vec::new();
        for id in needed {
            let Some(node) = read(id) else {
                return (500, goal);
            };
            let turns = remaining(node);
            total += if turns <= 0 { node.cost / 100 } else { turns };
            for prereq in node.prereqs.iter_ones() {
                if !known.contains(prereq) && !layer.contains(&prereq) {
                    layer.push(prereq);
                    if Some(prereq) != current {
                        next = prereq
                    }
                }
            }
        }
        needed = layer;
        if needed.is_empty() {
            break;
        }
    }
    if !needed.is_empty() || total <= 0 {
        return (500, goal);
    }
    if total <= 499
        && Some(next) != current
        && Some(goal) != current
        && let Some(n) = current.and_then(read)
    {
        total += remaining(n);
    }
    (total, next)
}

impl Research {
    pub(crate) fn new(v: &PlayerView<'_>) -> Self {
        Self {
            rates: v.research_yields(),
        }
    }
    pub(crate) fn tech_goal(&self, v: &PlayerView<'_>, t: TechKind) -> (i32, TechKind) {
        let p = v.player();
        let (time, next) = estimate(
            t.index(),
            p.current_tech.map(|t| t.index()),
            p.techs,
            self.rates.science,
            |i| {
                let t = TechKind::new(i as u16);
                Some(Node {
                    cost: v.technology_cost(t)?,
                    accumulated: p.tech_progress[i] + p.science_overflow.max(0),
                    prereqs: v.technology_node(t)?.prereqs,
                })
            },
        );
        (time, TechKind::new(next as u16))
    }
    pub(crate) fn civic_goal(&self, v: &PlayerView<'_>, c: CivicKind) -> (i32, CivicKind) {
        let p = v.player();
        let (time, next) = estimate(
            c.index(),
            p.current_civic.map(|c| c.index()),
            p.civics,
            self.rates.culture,
            |i| {
                let c = CivicKind::new(i as u16);
                Some(Node {
                    cost: v.civic_cost(c)?,
                    accumulated: p.civic_progress[i] + p.culture_overflow,
                    prereqs: v.civic_node(c)?.prereqs,
                })
            },
        );
        (time, CivicKind::new(next as u16))
    }
    pub(crate) fn tech(&self, v: &PlayerView<'_>, t: TechKind) -> i32 {
        self.tech_goal(v, t).0
    }
    pub(crate) fn civic(&self, v: &PlayerView<'_>, c: CivicKind) -> i32 {
        self.civic_goal(v, c).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn development_deduplicates_prerequisites_within_layers_and_adds_current_delay() {
        let read = |i: usize| {
            Some(Node {
                cost: 500,
                accumulated: if i == 5 { 250 } else { 0 },
                prereqs: BitMask128([0, 1, 1, 6, 8, 0][i]),
            })
        };
        assert_eq!(estimate(3, None, BitMask128(0), 200, read), (12, 0));
        assert_eq!(estimate(3, Some(5), BitMask128(0), 200, read), (14, 0));
        assert_eq!(estimate(3, Some(3), BitMask128(0), 200, read), (12, 0));
        assert_eq!(estimate(4, None, BitMask128(0), 200, read), (500, 4));
        assert_eq!(estimate(4, None, BitMask128(1), 200, read), (12, 2));
        assert_eq!(estimate(3, None, BitMask128(0), 0, read), (20, 0));
        assert_eq!(estimate(3, None, BitMask128(8), 0, read), (0, 3));
    }
}
