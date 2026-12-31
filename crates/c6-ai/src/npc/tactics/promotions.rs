//! XP2 values promotions against remembered hostile armies. The analysis
//! context differs from the predicates evaluated during an actual battle.
use super::*;
use c6_rules::{Channel, ModifierOp, Predicate, RuleFlag, UnitDef};
use c6_view::ReconPriority;

impl MinorSeat {
    pub(super) fn promotion(&self, v: &PlayerView<'_>, u: &Unit) -> Option<c6_core::PromotionKind> {
        let choices = v.iter_tactical_promotions(u.id);
        let cost = v.current_unit_cost(u.id)? as f32;
        let priority = v.recon_promotion_priority(u.id);
        let d = v.rules().unit(u.kind);
        // The heal is a stream over the short horizon and is common to all
        // choices. Keep it in the comparison against taking no promotion.
        let damage = (Unit::MAX_HP - u.hp).min(50);
        let heal = if damage > 0 {
            let efficiency = v.owned_cities().next().map_or(256, |(_, city)| {
                crate::npc::production::Military::assess(
                    v,
                    city,
                    &self.observations,
                    self.activation.efficiency_techs,
                )
                .efficiencies(v, d)
                .1
            });
            let rate = efficiency * i32::from(damage) / i32::from(Unit::MAX_HP);
            crate::npc::value::income(
                rate,
                v.game_speed().inverse_q8(512),
                v.game_speed().adjust(50),
            ) - rate
        } else {
            0
        };
        let mut best = None;
        let mut score = 0;
        for k in choices {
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
            let total = heal + 256 * value.max(5 * i32::from(p.tier));
            if total > score {
                score = total;
                best = Some(k);
            }
        }
        best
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
        self.activation
            .hostile_armies
            .iter()
            .filter_map(|&(kind, count)| {
                let enemy = v.rules().unit(kind);
                if enemy.melee <= 0 || !opponent_matches(condition, u, enemy) {
                    return None;
                }
                Some(
                    ((own + 0.04 * amount as f32 - f32::from(enemy.melee)).max(0.0) * count as f32)
                        as i32,
                )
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
