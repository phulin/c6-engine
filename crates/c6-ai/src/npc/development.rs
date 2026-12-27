//! XP2 expands three prerequisite layers, deduplicating within each layer.
//! Include time left on unrelated current research as a separate delay.
use c6_core::{BitMask128, CivicKind, TechKind, Yields};
use c6_view::PlayerView;

#[derive(Clone, Copy)]
pub(crate) struct Research<'a> {
    costs: Option<&'a Costs>,
    rates: Yields,
}
#[derive(Clone, Copy)]
struct Node {
    cost: i32,
    accumulated: i32,
    prereqs: BitMask128,
}

// Only a full research ballot traverses the whole tree. Share its
// observation-local costs across descendants and city bids.
pub(super) struct Costs {
    techs: Vec<Option<i32>>,
    civics: Vec<Option<i32>>,
}
impl Costs {
    pub(super) fn new(v: &PlayerView<'_>) -> Self {
        Self {
            techs: v
                .rules()
                .techs
                .iter()
                .map(|t| v.technology_cost(t.kind))
                .collect(),
            civics: v
                .rules()
                .civics
                .iter()
                .map(|c| v.civic_cost(c.kind))
                .collect(),
        }
    }
}

fn estimate(
    goal: usize,
    current: Option<usize>,
    known: BitMask128,
    rate: i32,
    read: impl Fn(usize) -> Option<Node>,
    include_delay: bool,
) -> (i32, usize) {
    if known.contains(goal) {
        return (0, goal);
    }
    let mut needed = BitMask128::EMPTY;
    needed.insert(goal);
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
        let mut layer = BitMask128::EMPTY;
        for id in needed.iter_ones() {
            let Some(node) = read(id) else {
                return (if include_delay { 500 } else { -1 }, goal);
            };
            let turns = remaining(node);
            total += if turns <= 0 { node.cost / 100 } else { turns };
            for prereq in node.prereqs.iter_ones() {
                if !known.contains(prereq) && layer.insert(prereq) {
                    if Some(prereq) != current {
                        next = prereq
                    }
                }
            }
        }
        needed = layer;
        if needed.0 == 0 {
            break;
        }
    }
    if needed.0 != 0 || total <= 0 {
        // Evaluate still records the last unmet prerequisite at the
        // depth cutoff. Such a leaf is not immediately researchable.
        return if include_delay {
            (500, goal)
        } else {
            (-1, next)
        };
    }
    if include_delay
        && total <= 499
        && Some(next) != current
        && Some(goal) != current
        && let Some(n) = current.and_then(read)
    {
        total += remaining(n);
    }
    (total, next)
}

impl Research<'_> {
    pub(super) fn with_costs(self, costs: &Costs) -> Research<'_> {
        Research {
            rates: self.rates,
            costs: Some(costs),
        }
    }

    pub(super) fn forecasts<'a>(
        v: &'a PlayerView<'_>,
    ) -> (Self, Vec<c6_view::ProductionForecast<'a>>) {
        let (rates, cities) = v.research_and_production();
        (Self { rates, costs: None }, cities)
    }
    #[cfg(test)]
    pub(crate) fn new(v: &PlayerView<'_>) -> Self {
        Self {
            rates: v.research_yields(),
            costs: None,
        }
    }
    pub(super) fn tech_cost(&self, v: &PlayerView<'_>, t: TechKind) -> Option<i32> {
        self.costs.map_or_else(
            || v.technology_cost(t),
            |costs| costs.techs.get(t.index()).copied().flatten(),
        )
    }
    pub(crate) fn tech_goal(&self, v: &PlayerView<'_>, t: TechKind) -> (i32, TechKind) {
        self.tech_estimate(v, t, true)
    }
    pub(super) fn tech_estimate(
        &self,
        v: &PlayerView<'_>,
        t: TechKind,
        include_delay: bool,
    ) -> (i32, TechKind) {
        let p = v.player();
        let mut known = p.techs;
        if !include_delay && v.rules().tech(t).repeatable {
            known.remove(t.index());
        }
        let (time, next) = estimate(
            t.index(),
            p.current_tech.map(|t| t.index()),
            known,
            self.rates.science,
            |i| {
                let t = TechKind::new(i as u16);
                Some(Node {
                    cost: self.tech_cost(v, t)?,
                    accumulated: p.tech_progress[i] + p.science_overflow.max(0),
                    prereqs: v.technology_node(t)?.prereqs,
                })
            },
            include_delay,
        );
        (time, TechKind::new(next as u16))
    }
    pub(super) fn civic_cost(&self, v: &PlayerView<'_>, c: CivicKind) -> Option<i32> {
        self.costs.map_or_else(
            || v.civic_cost(c),
            |costs| costs.civics.get(c.index()).copied().flatten(),
        )
    }
    pub(crate) fn civic_goal(&self, v: &PlayerView<'_>, c: CivicKind) -> (i32, CivicKind) {
        self.civic_estimate(v, c, true)
    }
    pub(super) fn civic_estimate(
        &self,
        v: &PlayerView<'_>,
        c: CivicKind,
        include_delay: bool,
    ) -> (i32, CivicKind) {
        let p = v.player();
        let mut known = p.civics;
        if !include_delay && v.rules().civic(c).repeatable {
            known.remove(c.index());
        }
        let (time, next) = estimate(
            c.index(),
            p.current_civic.map(|c| c.index()),
            known,
            self.rates.culture,
            |i| {
                let c = CivicKind::new(i as u16);
                Some(Node {
                    cost: self.civic_cost(v, c)?,
                    accumulated: p.civic_progress[i] + p.culture_overflow,
                    prereqs: v.civic_node(c)?.prereqs,
                })
            },
            include_delay,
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
        assert_eq!(estimate(3, None, BitMask128(0), 200, read, true), (12, 0));
        assert_eq!(
            estimate(3, Some(5), BitMask128(0), 200, read, true),
            (14, 0)
        );
        assert_eq!(
            estimate(3, Some(3), BitMask128(0), 200, read, true),
            (12, 0)
        );
        assert_eq!(estimate(4, None, BitMask128(0), 200, read, true), (500, 4));
        assert_eq!(estimate(4, None, BitMask128(1), 200, read, true), (12, 2));
        assert_eq!(estimate(3, None, BitMask128(0), 0, read, true), (20, 0));
        assert_eq!(estimate(3, None, BitMask128(8), 0, read, true), (0, 3));
    }
}
