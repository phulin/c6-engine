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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapturePreview {
    pub kind: UnitKind,
    /// XP2 displays the threshold before formation and placement checks.
    pub chance: u8,
}

pub(super) fn preview(
    r: &CompiledRules,
    s: &GameState,
    a: &Unit,
    b: &Unit,
) -> Option<CapturePreview> {
    let kind = match r.unit(a.kind).combat_capture {
        Some(c6_rules::CombatCapture::Original) => b.kind,
        Some(c6_rules::CombatCapture::Replace(kind)) => kind,
        None if r.unit(b.kind).cavalry_opponent()
            && modifiers::has_ability(r, s, a, c6_rules::RuleFlag::CaptureCavalry) =>
        {
            b.kind
        }
        None => return None,
    };
    if r.unit(a.kind).domain != r.unit(b.kind).domain
        || !r.unit(b.kind).is_combat()
        || modifiers::is_barbarian_player(s, b.owner)
    {
        return None;
    }
    let attack = [AttackMode::Melee, AttackMode::Ranged, AttackMode::Bombard]
        .map(|mode| weapon_strength(r, s, a, mode))
        .into_iter()
        .max()
        .unwrap();
    let defense = weapon_strength(r, s, b, AttackMode::Melee);
    Some(CapturePreview {
        kind,
        chance: chance(attack - defense) as u8,
    })
}

pub(super) fn roll(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    attacker: UnitId,
    defender: UnitId,
    preview: Option<CapturePreview>,
) -> Option<UnitKind> {
    let prize = preview?;
    if !crate::movement::capture::compatible(r, w.state(), attacker, defender) {
        return None;
    }
    (w.gameplay_rng().below(100) <= u32::from(prize.chance)).then_some(prize.kind)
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
