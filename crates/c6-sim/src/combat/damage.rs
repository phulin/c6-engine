//! XP2 damage uses a Q8 exponent followed by single-precision multiplication.
//! Compile the factors once so replays never depend on the platform expf.
use super::{COMBAT_BASE_DAMAGE, COMBAT_POWER_SCALING};

// At this strength gap all legal rolls saturate even an i32 HP cap.
const LIMIT: i32 = 540;
const EXP_LIMIT: i32 = 10 * LIMIT;
static MULTIPLIER: [f32; (2 * EXP_LIMIT + 1) as usize] = {
    // Sum exp(1/256) to f64 precision before building the two halves.
    let mut factor = 1.0;
    let mut i = 12;
    while i > 0 {
        factor = 1.0 + factor * (COMBAT_POWER_SCALING / 10.0) / i as f64;
        i -= 1;
    }
    let mut table = [1.0; (2 * EXP_LIMIT + 1) as usize];
    let center = EXP_LIMIT as usize;
    let mut power = 1.0;
    let mut gap = 1;
    while gap <= center {
        power *= factor;
        table[center + gap] = power as f32;
        table[center - gap] = (1.0 / power) as f32;
        gap += 1;
    }
    table
};

/// Damage rounded to nearest HP, with the same cap for forecasts and execution.
#[inline]
pub fn compute_damage(attacker_str: i32, defender_str: i32, roll: i32, max_hp: i32) -> i32 {
    if attacker_str <= 0 {
        return 1;
    }
    if defender_str <= 0 {
        return max_hp;
    }
    let diff = (attacker_str - defender_str).clamp(-LIMIT, LIMIT);
    let base = COMBAT_BASE_DAMAGE.saturating_add(roll) as f32;
    let damage = base * MULTIPLIER[(10 * diff + EXP_LIMIT) as usize] + 0.5;
    (damage as i32).clamp(1, max_hp.max(1))
}

/// Air combat retains fractional strength through the Q8 exponent product.
/// The garrison's outer-defense mitigation is applied before the HP cap.
pub(super) fn damage_q8(attack: i32, defense: i32, roll: i32, cap: i32, mitigation: i32) -> i32 {
    if defense == 0 {
        return cap;
    }
    if attack == 0 {
        return 1;
    }
    let exponent = (((attack - defense) * 10) >> 8).clamp(-EXP_LIMIT, EXP_LIMIT);
    let base = (COMBAT_BASE_DAMAGE + roll) as f32;
    let raw = (base * MULTIPLIER[(exponent + EXP_LIMIT) as usize] + 0.5) as i32;
    (raw - (i64::from(raw) * i64::from(mitigation) / 256) as i32).clamp(1, cap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::COMBAT_MAX_EXTRA_DAMAGE;
    #[test]
    fn every_roll_and_strength_gap_matches_the_original_formula() {
        for diff in -600..=600 {
            for roll in 0..COMBAT_MAX_EXTRA_DAMAGE as i32 {
                let exponent = (diff * 10) as f32 / 256.0;
                let exact = ((24 + roll) as f32 * exponent.exp() + 0.5).floor() as i32;
                for hp in [100, 200, 400, i16::MAX as i32, i32::MAX] {
                    assert_eq!(
                        compute_damage(601 + diff, 601, roll, hp),
                        exact.clamp(1, hp),
                        "{diff} / {roll} / {hp}"
                    );
                }
            }
        }
        assert_eq!(compute_damage(25, 20, 6, 100), 36);
        assert_eq!(compute_damage(0, 99, 0, 200), 1);
        assert_eq!(compute_damage(99, 0, 0, 200), 200);
    }
}
