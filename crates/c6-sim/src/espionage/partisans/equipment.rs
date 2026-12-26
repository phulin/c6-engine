//! UnitProduction::GetBestUnitWith uses the target's military intelligence.
//! Selection is deterministic. There is no cost divisor in the final score.
use crate::{combat::efficiency, economy::stockpile};
use c6_core::UnitKind;
use c6_rules::{CompiledRules, UnitDef, barbarians::RecruitTag};
use c6_state::{GameState, Player};

const ONE: i64 = 256;

#[derive(Default, Clone, Copy)]
struct Score {
    own: i64,
    enemy: i64,
    all: i64,
}

fn score(rules: &CompiledRules, state: &GameState, p: &Player, unit: &UnitDef) -> Score {
    let mut sums = Score::default();
    let mut counts = Score::default();
    for report in p.espionage.armies() {
        let known = rules.unit(report.kind);
        if known.melee == 0
            || known.obsolete_tech.is_some_and(|t| p.has_tech(t))
            || !state
                .players()
                .get(report.owner)
                .is_some_and(|who| who.alive)
        {
            continue;
        }
        let cost = efficiency::against(known, unit);
        counts.all += 1;
        sums.all += cost;
        if state.is_at_war(p.id, report.owner) {
            counts.enemy += 1;
            sums.enemy += cost;
        }
        if p.id == report.owner {
            counts.own += 1;
            sums.own += cost;
        }
    }
    let mut result = if counts.all == 0 {
        Score {
            own: ONE,
            enemy: ONE,
            all: ONE,
        }
    } else if sums.all > 0 {
        Score {
            own: counts.own * ONE * ONE / sums.own.max(ONE),
            enemy: if sums.enemy > 0 {
                counts.enemy * ONE * ONE / sums.enemy
            } else {
                0
            },
            all: counts.all * ONE * ONE / sums.all,
        }
    } else {
        sums
    };
    if unit.flags.unique {
        result.enemy = result.enemy * 5 / 4;
        result.all = result.all * 5 / 4;
    }
    result
}

fn eligible(rules: &CompiledRules, state: &GameState, p: &Player, u: &UnitDef) -> bool {
    if u.prereq_tech.is_some_and(|t| !p.has_tech(t))
        || u.prereq_civic.is_some_and(|c| !p.has_civic(c))
        || u.obsolete_tech.is_some_and(|t| p.has_tech(t))
        || u.flags.unique && !p.unique_units.contains(u.kind.index())
        || rules
            .leader(p.leader)
            .is_some_and(|l| l.unit(u.kind) != u.kind)
    {
        return false;
    }
    if let Some(resource) = u.prereq_resource {
        if stockpile::available(rules, state, p, resource) <= 0 {
            return false;
        }
        if u.resource_upkeep > 0 {
            let units: i32 = p
                .units
                .iter()
                .filter_map(|&id| state.units().get(id))
                .map(|unit| rules.unit(unit.kind))
                .filter(|def| def.prereq_resource == Some(resource))
                .map(|def| i32::from(def.resource_upkeep))
                .sum();
            let plants = p
                .power_fuel
                .iter()
                .find(|(r, _)| *r == resource)
                .map_or(0, |&(_, n)| n);
            if stockpile::accumulation(rules, state, p)[resource.index()] <= units + plants {
                return false;
            }
        }
    }
    true
}

pub(super) fn choose(
    rules: &CompiledRules,
    state: &GameState,
    p: &Player,
    tag: RecruitTag,
) -> Option<UnitKind> {
    let mut ranked: Vec<_> = rules
        .units
        .iter()
        .filter(|u| u.rebel_role == Some(tag) && eligible(rules, state, p, u))
        .map(|u| (u, score(rules, state, p, u)))
        .collect();
    // The rebellion passes the host as the opponent. Prefer counters to
    // its own army first, then compare wartime and overall efficiency.
    ranked.sort_unstable_by_key(|(u, s)| {
        (
            std::cmp::Reverse((s.own, s.enemy, s.all, u.melee.max(u.ranged))),
            u.collection_index,
        )
    });
    let mut best = None;
    let mut minimum = (-1, -1);
    for (u, s) in ranked {
        if s.enemy > minimum.0 && s.all > minimum.1 {
            minimum = (s.enemy, s.all);
            best = Some(u.kind);
        }
    }
    best
}
