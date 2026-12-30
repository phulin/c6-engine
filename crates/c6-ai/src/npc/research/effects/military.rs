//! XP2's effect analyzer, as distinct from combat resolution. GrantAbility
//! evaluates the attached modifier for each collection subject. It doesn't
//! check the ability's unit tags. Unsupported requirements are omitted, so
//! an empty TEST_ALL passes and an empty TEST_ANY (Finest Hour) fails.
use super::*;
use c6_core::{BitSet, PlotId};
use c6_rules::AttackMode;
use c6_sim::state::PlayerKind;

pub(super) fn analyzed_grant(p: &Predicate) -> bool {
    match p {
        Predicate::Always | Predicate::ReligiousUnit | Predicate::Any(_) => true,
        Predicate::All(ps) => ps.iter().any(|p| {
            matches!(
                p,
                Predicate::CombatAttacking
                    | Predicate::CombatNearOwned(0)
                    | Predicate::OpponentEraAtLeast(_)
            )
        }),
        _ => false,
    }
}

// PlayerUnitStrengthEffect uses the largest advantage over a single hostile
// type, capped at ten points. The scaling parameter is a float in this case.
fn advantage(ours: i32, amount: i32, opponents: &[(u8, i32, i32)]) -> i32 {
    let adjusted = ours as f32 + 0.04_f32 * amount as f32;
    opponents
        .iter()
        .take(51)
        .filter(|(_, strength, _)| *strength > 0)
        .map(|&(_, strength, count)| {
            (((adjusted - strength as f32).max(0.0) * count as f32) as i32).min(10)
        })
        .max()
        .unwrap_or(0)
        * ONE
}

impl Effects<'_> {
    pub(super) fn granted_strength(&self, amount: i32) -> i32 {
        self.combat_strength(amount, false)
    }

    pub(super) fn combat_strength(&self, amount: i32, attach: bool) -> i32 {
        let v = self.view;
        let mut opponents = Vec::<(u8, i32, i32)>::new();
        for s in self
            .memory
            .iter()
            .filter(|s| s.side == PlayerKind::Major && v.is_at_war(s.owner))
        {
            let d = v.rules().unit(s.kind);
            match opponents.binary_search_by_key(&d.collection_index, |row| row.0) {
                Ok(i) => opponents[i].2 += 1,
                Err(i) => opponents.insert(i, (d.collection_index, i32::from(d.melee), 1)),
            }
        }
        if opponents.is_empty() {
            return 0;
        }
        let mut total = 0;
        for (id, u) in v.owned_units().take(51) {
            if attach && v.rules().unit(u.kind).class == UnitClass::Religious {
                continue;
            }
            let bonus = advantage(
                v.observed_weapon(id, AttackMode::Melee).unwrap_or(0),
                amount,
                &opponents,
            );
            // Wars of Religion uses AttachModifier, which assigns the last
            // subject's result. GrantAbility accumulates instead.
            if attach {
                total = bonus;
            } else {
                total += bonus;
            }
        }
        total
    }

    pub(super) fn wounds(&self, pct: i32) -> i32 {
        let v = self.view;
        let trained = v.player().highest_melee_strength.max(1) as f32;
        v.owned_units()
            .take(51)
            .map(|(id, _)| {
                let ratio = v.observed_weapon(id, AttackMode::Melee).unwrap_or(0) as f32 / trained;
                whole((pct as f32 * (ratio * 0.5) * 0.01 * ONE as f32) as i32)
            })
            .sum()
    }

    pub(super) fn discipline(&self, amount: i32, horizon: i32) -> i32 {
        let v = self.view;
        let mut regional = Vec::new();
        let mut common = 0;
        let mut danger = false;
        for s in self.memory.iter().filter(|s| s.age <= 10) {
            let d = v.rules().unit(s.kind);
            let strength = i32::from(d.melee.max(d.ranged));
            let diff = if s.owner == v.actor() {
                -strength
            } else if s.side == PlayerKind::Barbarian {
                danger |= strength > 0;
                strength
            } else {
                continue;
            };
            // ArmyKnowledge::UnitsIn tests area OR region. The caller
            // supplies no region, matching all unassigned sightings.
            if v.has_observed_region(s.plot) {
                regional.push((s.plot, diff));
            } else {
                common += diff;
            }
        }
        if !danger {
            return 0;
        }
        let rate = ((0.04_f32 * amount as f32).exp() * ONE as f32) as i32;
        let mut locations = v
            .owned_units()
            .take(51)
            .filter(|(_, u)| v.rules().unit(u.kind).is_combat())
            .map(|(_, u)| u.plot)
            .collect::<Vec<_>>();
        let mut count = 0;
        if regional.is_empty() {
            count = if common > 0 {
                locations.len() as i32
            } else {
                0
            };
        } else {
            while let Some(start) = locations.pop() {
                let area = observed_area(v, start);
                let diff = common
                    + regional
                        .iter()
                        .filter(|(p, _)| area.contains(p.index()))
                        .map(|(_, n)| *n)
                        .sum::<i32>();
                let before = locations.len();
                locations.retain(|p| !area.contains(p.index()));
                if diff > 0 {
                    count += (1 + before - locations.len()) as i32;
                }
            }
        }
        count * whole(self.stream(rate, horizon))
    }
}

// Only join areas through explored terrain. A path through the fog cannot
// be inferred from a policy preference.
fn observed_area(v: &PlayerView<'_>, origin: PlotId) -> BitSet {
    let mut area = BitSet::new(v.plot_count());
    let Some(tile) = v.remembered_plot(origin) else {
        return area;
    };
    let water = tile.terrain.is_water();
    let mut pending = vec![origin];
    area.insert(origin.index());
    while let Some(p) = pending.pop() {
        for next in v.neighbors(p) {
            if next.is_some()
                && !area.contains(next.index())
                && let Some(m) = v.remembered_plot(next)
                && m.terrain != c6_rules::Terrain::Mountain
                && m.terrain.is_water() == water
            {
                area.insert(next.index());
                pending.push(next);
            }
        }
    }
    area
}
