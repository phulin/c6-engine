//! XP2 combat capture uses base weapon strength, before terrain, health
//! and temporary combat modifiers. Compare the rolled number inclusively.
use super::*;
use c6_core::UnitKind;

fn chance(difference: i32) -> i32 {
    // Compute the Q8 ratio before multiplying by 50. AsInt then rounds
    // toward negative infinity even though the division truncates to zero.
    let ratio = difference * 256 / 20;
    (50 + ((50 * ratio) >> 8)).clamp(0, 100)
}

pub(super) fn roll(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    attacker: UnitId,
    defender: UnitId,
) -> Option<UnitKind> {
    let s = w.state();
    let a = s.units().get(attacker)?;
    let kind = r.unit(a.kind).capture_combat_as?;
    let b = s.units().get(defender)?;
    if r.unit(a.kind).domain != r.unit(b.kind).domain
        || !r.unit(b.kind).is_combat()
        || modifiers::is_barbarian_player(s, b.owner)
        || !crate::movement::capture::compatible(r, s, attacker, defender)
    {
        return None;
    }
    let diff = air::combat_base(r, s, a) - air::combat_base(r, s, b);
    (w.gameplay_rng().below(100) <= chance(diff) as u32).then_some(kind)
}

#[cfg(test)]
mod tests {
    #[test]
    fn q8_capture_bonus_is_truncated_before_final_floor() {
        for (diff, expected) in [
            (-21, 0),
            (-3, 42),
            (0, 50),
            (2, 54),
            (8, 69),
            (20, 100),
            (24, 100),
        ] {
            assert_eq!(super::chance(diff), expected);
        }
    }
}
