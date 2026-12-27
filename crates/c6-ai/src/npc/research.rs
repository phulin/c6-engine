//! Evaluate the visible tree before selecting the next prerequisite.
//! The chosen technology goal survives an activation and a checkpoint.
use super::{MinorSeat, development::Research};
use c6_core::{BitMask128, CivicKind, Rng, TechKind};
use c6_sim::ProgressionOrder;
use c6_view::PlayerView;
mod effects;
mod preferences;
mod previews;
mod scores;
pub(super) use preferences::Preferences;
pub(super) use previews::Previews;
use scores::{Goal, Scores};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Track {
    #[default]
    Technology,
    Civic,
    Complete,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    id: usize,
    next: usize,
    turns: i32,
    index: u16,
    prereqs: BitMask128,
    solo: i32,
    full: i32,
    leaf: bool,
}

fn aggregate(rows: &mut [Entry], known: BitMask128, tech: bool) {
    let mut referenced = 0;
    for row in rows.iter() {
        referenced |= row.prereqs.0
    }
    for i in 0..rows.len() {
        rows[i].leaf = !BitMask128(referenced).contains(i);
        if rows[i].turns <= 0 {
            continue;
        }
        // A tech retains its own negative score outside the time
        // horizon. Civics instead clamp each layer, including the goal.
        let mut total = if tech {
            rows[i].solo
        } else {
            rows[i].solo.max(0)
        };
        let mut layer = rows[i].prereqs;
        for _ in 1..3 {
            if tech {
                layer.0 &= !known.0
            }
            let mut next = BitMask128::EMPTY;
            for j in layer.iter_ones() {
                total += rows[j].solo.max(0);
                next.0 |= rows[j].prereqs.0
            }
            layer = next;
        }
        rows[i].full = total;
    }
}

fn better(incumbent: Entry, other: Entry, tech: bool) -> bool {
    if tech {
        if incumbent.next == other.next && (incumbent.turns <= 0 || other.turns <= 0) {
            return other.turns > incumbent.turns;
        }
        if incumbent.leaf != other.leaf {
            if incumbent.leaf && incumbent.id == incumbent.next && other.id != other.next {
                return false;
            }
            if other.leaf && other.id == other.next && incumbent.id != incumbent.next {
                return true;
            }
        }
    } else if incumbent.turns <= 0 || other.turns <= 0 {
        return other.turns > incumbent.turns;
    }
    other.full > incumbent.full
}

fn best(rows: &[Entry], tech: bool) -> Option<Entry> {
    let mut choices = rows.iter().filter(|r| r.turns != 0).collect::<Vec<_>>();
    choices.sort_unstable_by_key(|r| (r.index, r.id));
    choices
        .into_iter()
        .copied()
        .reduce(|a, b| if better(a, b, tech) { b } else { a })
}
impl MinorSeat {
    pub(super) fn choose_research(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
    ) -> Option<ProgressionOrder> {
        let p = v.player();
        if p.cities.is_empty() || self.activation.research == Track::Complete {
            return None;
        }
        let technology = self.activation.research == Track::Technology;
        if technology {
            self.preferences.activate(v);
        }
        let research = Research::new(v);
        let scores = Scores::new(v, &self.observations, research);
        let mut requests = Vec::new();
        for (kind, _, bid) in self.development.worker_goals(v) {
            let d = v.rules().improvement(kind);
            requests.push((d.prereq_tech, d.prereq_civic, bid));
        }
        for (kind, _, bid) in self.development.district_goals(v) {
            let d = v.rules().district(kind);
            requests.push((d.prereq_tech, d.prereq_civic, bid));
        }
        requests.extend(
            self.development
                .clearance_goals(v)
                .map(|(tech, bid)| (Some(tech), None, bid)),
        );
        for science in [true, false] {
            if science && !technology {
                continue;
            }
            self.activation.research = if science {
                Track::Civic
            } else {
                Track::Complete
            };
            let r = v.rules();
            let n = if science {
                r.techs.len()
            } else {
                r.civics.len()
            };
            let mut rows = Vec::with_capacity(n);
            for id in 0..n {
                let (goal, index, prereqs, turns, next) = if science {
                    let d = &r.techs[id];
                    let (turns, next) = research.tech_estimate(v, d.kind, false);
                    (
                        Goal::Tech(d.kind),
                        d.collection_index,
                        v.technology_node(d.kind).map(|n| n.prereqs),
                        turns,
                        next.index(),
                    )
                } else {
                    let d = &r.civics[id];
                    let (turns, next) = research.civic_estimate(v, d.kind, false);
                    (
                        Goal::Civic(d.kind),
                        d.collection_index,
                        v.civic_node(d.kind).map(|n| n.prereqs),
                        turns,
                        next.index(),
                    )
                };
                // Unknown Future Era nodes have no visible edges. Treating
                // one as a leaf can displace a real prerequisite chain.
                let turns = if prereqs.is_some() { turns } else { 0 };
                let solo = if turns > 0 {
                    scores.solo(v, goal, turns, &self.previews)
                } else {
                    0
                };
                rows.push(Entry {
                    id,
                    next,
                    index,
                    turns,
                    solo,
                    prereqs: prereqs.unwrap_or_default(),
                    full: 0,
                    leaf: false,
                });
            }
            if !science {
                // Policy analysts read the just-computed solo civic values.
                // Their results do not affect the current civic priority.
                let effects = effects::Effects::new(v);
                self.previews.refresh(
                    v,
                    |c| rows[c.index()].solo,
                    |g, horizon| effects.government(g, horizon),
                    |p, horizon| effects.policy(&p.modifiers, horizon),
                );
                if p.current_civic.is_some() {
                    return None;
                }
            }
            aggregate(&mut rows, if science { p.techs } else { p.civics }, science);
            if science {
                for row in &mut rows {
                    if row.turns > 0 && self.preferences.favors(v, r.techs[row.id].kind) {
                        row.full = (row.full * 3) >> 1;
                    }
                }
            }
            for &(tech, civic, bid) in &requests {
                let index = if science {
                    tech.map(|t| t.index())
                } else {
                    civic.map(|c| c.index())
                };
                if let Some(i) = index
                    && (!science || rows[i].solo >= 0)
                    && rows[i].turns != 0
                {
                    // AddGoalTechNode passes an integer to its contract.
                    rows[i].full += bid / 256 * 256;
                }
            }
            let candidate = best(&rows, science);
            if science {
                let target = &mut self.research_target;
                let mut legal = v.available_techs();
                legal.sort_by_key(|&t| r.tech(t).collection_index);
                if let Some(current) = p.current_tech {
                    // Research::DoTurnActivate protects research already in
                    // progress with ten times AI_CURRENT_TASK_BIAS (80).
                    let old = rows[target.unwrap_or(current).index()].full;
                    let challenger = rows
                        .iter()
                        .filter(|e| e.turns != 0)
                        .min_by_key(|e| (std::cmp::Reverse(e.full), e.index));
                    if !challenger.is_some_and(|e| {
                        e.next != current.index()
                            && e.next == e.id
                            && e.full > old + 800 * 256
                            && legal.contains(&r.techs[e.next].kind)
                    }) {
                        continue;
                    }
                }
                if let Some(e) =
                    candidate.filter(|e| e.turns > 0 && legal.contains(&r.techs[e.next].kind))
                {
                    *target = Some(TechKind::new(e.id as u16));
                    let tech = r.techs[e.next].kind;
                    if p.current_tech != Some(tech) {
                        return Some(ProgressionOrder::ChooseTech { tech });
                    }
                } else if target.is_none_or(|t| p.has_tech(t)) {
                    legal.retain(|&t| !p.has_tech(t));
                    if !legal.is_empty() {
                        let tech = legal[rng.draw_index(legal.len())];
                        *target = None;
                        return Some(ProgressionOrder::ChooseTech { tech });
                    }
                }
            } else {
                let mut legal = v.available_civics();
                legal.sort_by_key(|&c| r.civic(c).collection_index);
                if let Some(e) = candidate.filter(|e| legal.contains(&r.civics[e.next].kind)) {
                    return Some(ProgressionOrder::ChooseCivic {
                        civic: CivicKind::new(e.next as u16),
                    });
                }
                legal.retain(|&c| !p.has_civic(c));
                if !legal.is_empty() {
                    return Some(ProgressionOrder::ChooseCivic {
                        civic: legal[rng.draw_index(legal.len())],
                    });
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: usize, solo: i32, prereqs: u128) -> Entry {
        Entry {
            id,
            solo,
            prereqs: BitMask128(prereqs),
            full: 0,
            leaf: false,
            index: id as u16,
            next: id,
            turns: 2,
        }
    }
    #[test]
    fn prerequisites_are_counted_once_per_layer_and_only_civic_goals_clamp() {
        let mut rows = [row(0, 3, 0), row(1, 5, 1), row(2, 7, 1), row(3, -22, 6)];
        aggregate(&mut rows, BitMask128::EMPTY, true);
        assert_eq!(rows[3].full, -7);
        assert_eq!(rows.map(|r| r.leaf), [false, false, false, true]);
        aggregate(&mut rows, BitMask128::EMPTY, false);
        assert_eq!(rows[3].full, 15);
        aggregate(&mut rows, BitMask128(1), true);
        assert_eq!(rows[3].full, -10);
    }
    #[test]
    fn ready_leaf_overrides_an_indirect_tech_and_civic_ties_keep_collection_order() {
        let mut direct = row(0, 2, 0);
        direct.leaf = true;
        direct.full = 2;
        let mut indirect = row(2, 5, 2);
        indirect.full = 50;
        indirect.next = 1;
        assert_eq!(best(&[direct, indirect], true).unwrap().id, 0);
        assert_eq!(best(&[direct, indirect], false).unwrap().id, 2);
        indirect.full = direct.full;
        indirect.index = 1;
        direct.index = 2;
        assert_eq!(best(&[direct, indirect], false).unwrap().id, 2);
        indirect.turns = -1;
        assert_eq!(best(&[direct, indirect], false).unwrap().id, 0);
    }
}
