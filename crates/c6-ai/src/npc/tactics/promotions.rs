//! XP2 values promotions against remembered hostile armies. The analysis
//! context differs from the predicates evaluated during an actual battle.
use super::*;
use c6_rules::{Channel, ModifierOp, Predicate, RuleFlag, UnitDef};
use c6_sim::state::PlayerKind;
use c6_view::ReconPriority;

impl MinorSeat {
    pub(super) fn promotion(&self, v: &PlayerView<'_>, u: &Unit) -> Option<c6_core::PromotionKind> {
        let mut choices = v.iter_tactical_promotions(u.id).peekable();
        let first = choices.next()?;
        if choices.peek().is_none() {
            return Some(first);
        }
        let cost = v.current_unit_cost(u.id)? as f32;
        let priority = v.recon_promotion_priority(u.id);
        let d = v.rules().unit(u.kind);
        // Healing value is identical for every candidate. Keep the first
        // definition in the event of a tie, including ties at the tier floor.
        std::iter::once(first).chain(choices).min_by_key(|&k| {
            let p = v.rules().promotion(k);
            let mut value = 0;
            for m in &p.modifiers {
                use ModifierOp::{Add, SetFlag};
                value += match (&m.op, m.channel) {
                    (SetFlag(RuleFlag::IgnoreHills | RuleFlag::IgnoreWoods), _) => {
                        (0.33 * cost) as i32
                            * if priority == Some(ReconPriority::Terrain) {
                                2
                            } else {
                                1
                            }
                    }
                    (SetFlag(RuleFlag::SeeThroughFeatures), _) => {
                        (0.25 * cost) as i32
                            * if priority == Some(ReconPriority::Sight) {
                                2
                            } else {
                                1
                            }
                    }
                    (SetFlag(RuleFlag::AttackAfterMoving), _)
                        if !v.can_attack_after_moving(u.id) =>
                    {
                        (0.1 * cost) as i32
                    }
                    (Add(n), Channel::MovementAllowance) if d.is_combat() => {
                        (0.33 * *n as f32 * cost) as i32
                    }
                    (Add(n), Channel::SightRange) => v
                        .unit_sight(u.id)
                        .filter(|&s| s > 0)
                        .map_or(0, |s| (0.25 * *n as f32 * cost / s as f32) as i32),
                    (Add(n), Channel::CombatStrength) => {
                        self.strength_value(v, u, &m.predicate, *n)
                    }
                    _ => 0,
                };
            }
            std::cmp::Reverse(value.max(5 * i32::from(p.tier)))
        })
    }

    fn strength_value(
        &self,
        v: &PlayerView<'_>,
        u: &Unit,
        condition: &Predicate,
        amount: i32,
    ) -> i32 {
        let own = v
            .observed_weapon(u.id, AttackMode::Melee)
            .unwrap_or_default() as f32;
        let mut counts = Vec::<(c6_core::UnitKind, i32)>::new();
        for s in self
            .observations
            .iter()
            .filter(|s| s.side == PlayerKind::Major && v.is_at_war(s.owner))
        {
            let enemy = v.rules().unit(s.kind);
            if enemy.melee <= 0 || !opponent_matches(condition, u, enemy) {
                continue;
            }
            if let Some((_, count)) = counts.iter_mut().find(|c| c.0 == s.kind) {
                *count += 1
            } else {
                counts.push((s.kind, 1))
            }
        }
        counts
            .into_iter()
            .map(|(kind, count)| {
                let enemy = f32::from(v.rules().unit(kind).melee);
                ((own + 0.04 * amount as f32 - enemy).max(0.0) * count as f32) as i32
            })
            .max()
            .unwrap_or(0)
            .min(10)
    }
}

// The requirement analyzer assumes attacking, accepts nested requirement
// sets and uses the acting unit for the opponent fortification test.
fn opponent_matches(condition: &Predicate, u: &Unit, enemy: &UnitDef) -> bool {
    let test = |term: &Predicate| match term {
        Predicate::CombatDefending => false,
        Predicate::CombatVsUnitClass(k) => enemy.promotion_class == *k,
        Predicate::CombatVsDomain(domain) => enemy.domain == *domain,
        Predicate::CombatVsFortified => u.fortified_turns > 0,
        _ => true,
    };
    match condition {
        Predicate::Any(terms) => terms.iter().any(test),
        Predicate::All(terms) => terms.iter().all(test),
        term => test(term),
    }
}
