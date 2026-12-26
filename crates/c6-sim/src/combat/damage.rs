//! Integer approximation of exp(diff / 25). Even an i32 HP cap saturates
//! before +540 and a minimum roll rounds down to the damage floor by -540.
use super::COMBAT_BASE_DAMAGE;
const LIMIT: i32 = 540;
const ONE: u128 = 1 << 60;

// exp(±1/25), independently rounded to Q60. Split the product so even
// the largest positive table entry fits without an intermediate overflow.
const fn advance(x: u128, factor: u128) -> u128 {
    (x >> 60) * factor + (((x & (ONE - 1)) * factor + ONE / 2) >> 60)
}

static MULTIPLIER: [u128; 1081] = {
    let mut table = [ONE; 1081];
    let center = LIMIT as usize;
    let mut i = 1;
    while i <= center {
        table[center + i] = advance(table[center + i - 1], 1_199_973_123_792_905_491);
        table[center - i] = advance(table[center - i + 1], 1_107_714_805_797_865_125);
        i += 1;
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
    let base = (i64::from(COMBAT_BASE_DAMAGE) + i64::from(roll)).max(0) as u128;
    let damage = (base * MULTIPLIER[(diff + LIMIT) as usize] + ONE / 2) >> 60;
    damage.max(1).min(max_hp.max(1) as u128) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{COMBAT_MAX_EXTRA_DAMAGE, COMBAT_POWER_SCALING};
    #[test]
    fn every_roll_and_strength_gap_matches_the_original_formula() {
        for diff in -600..=600 {
            for roll in 0..COMBAT_MAX_EXTRA_DAMAGE as i32 {
                let exact = (f64::from(COMBAT_BASE_DAMAGE + roll)
                    * (COMBAT_POWER_SCALING * f64::from(diff)).exp())
                .round() as i32;
                for hp in [100, 200, 400, i16::MAX as i32, i32::MAX] {
                    assert_eq!(
                        compute_damage(601 + diff, 601, roll, hp),
                        exact.clamp(1, hp),
                        "{diff} / {roll} / {hp}"
                    );
                }
            }
        }
        assert_eq!(compute_damage(0, 99, 0, 200), 1);
        assert_eq!(compute_damage(99, 0, 0, 200), 200);
    }
}
