//! Neutral two-way combat used for production and XP2 rebel equipment.
//! Both participants start at full health without terrain or player effects.
use super::{COMBAT_FORECAST_ROLL, compute_damage, matchup};
use crate::{AttackMode, Domain, UnitDef};

const ONE: i64 = 256;

/// Candidates form contiguous rows because each is compared to a whole army.
/// The two directions need independent rounding and anti-air adjustments.
pub(crate) fn compile(units: &[UnitDef]) -> Box<[u32]> {
    units
        .iter()
        .flat_map(|candidate| {
            units
                .iter()
                .map(move |known| against(known, candidate) as u32)
        })
        .collect()
}

/// Damage dealt and received by the acting unit.
fn exchange(a: &UnitDef, b: &UnitDef) -> (i64, i64) {
    if a.domain == Domain::Air {
        // GenerateAirCombatResults starts at combat strength. Only a ground
        // target switches the strike to ranged or bombard strength.
        let (mode, base) = if b.domain == Domain::Air || a.ranged == a.bombard {
            (AttackMode::Melee, a.melee)
        } else if a.ranged > a.bombard {
            (AttackMode::Ranged, a.ranged)
        } else {
            (AttackMode::Bombard, a.bombard)
        };
        let fighter = b.promotion_class == crate::UnitClass::AirFighter;
        let defense = if !fighter && b.anti_air > 0 {
            b.anti_air
        } else {
            b.melee
        };
        let atk = i32::from(base) + matchup(a, Some(b), false, true, mode);
        let def = i32::from(defense) + matchup(b, Some(a), false, false, mode);
        return (
            i64::from(compute_damage(atk, def, COMBAT_FORECAST_ROLL, 100)),
            if fighter || b.anti_air > 0 {
                i64::from(compute_damage(def, atk, COMBAT_FORECAST_ROLL, 100))
            } else {
                0
            },
        );
    }
    let (mode, base) = if a.ranged > a.bombard.max(a.melee) {
        (AttackMode::Ranged, a.ranged)
    } else if a.bombard > a.ranged.max(a.melee) {
        (AttackMode::Bombard, a.bombard)
    } else {
        (AttackMode::Melee, a.melee)
    };
    let attack = i32::from(base) + matchup(a, Some(b), false, true, mode);
    let defense = i32::from(b.melee) + matchup(b, Some(a), false, false, mode);
    let damage = |a, b| i64::from(compute_damage(a, b, COMBAT_FORECAST_ROLL, 100));
    (
        damage(attack, defense),
        if mode == AttackMode::Melee {
            damage(defense, attack)
        } else {
            0
        },
    )
}

/// Relative efficiency of a known unit against a candidate, in Q8.
/// The first definition gets the strict range comparison, even when the
/// query asks for the reverse matchup.
fn against(known: &UnitDef, candidate: &UnitDef) -> i64 {
    if known.kind == candidate.kind {
        return ONE;
    }
    let reverse = known.collection_index > candidate.collection_index;
    // XP2 fills both directions in collection order. A civilian in the
    // second slot gets a neutral reverse entry even against a combat unit.
    let civilian = |u: &UnitDef| u.melee.max(u.ranged).max(u.bombard) == 0 && u.anti_air == 0;
    match (civilian(known), civilian(candidate)) {
        (true, true) => return ONE,
        (false, true) => return 100 * ONE,
        (true, false) => return if reverse { ONE } else { ONE / 100 },
        (false, false) => {}
    }
    let (a, b) = if reverse {
        (candidate, known)
    } else {
        (known, candidate)
    };
    let (hit_b, ret_a) = exchange(a, b);
    let (hit_a, ret_b) = exchange(b, a);
    let air_duel = (a.anti_air > 0) != (b.anti_air > 0)
        && (a.domain == Domain::Air) != (b.domain == Domain::Air);
    let free = |u: &UnitDef, opponent: &UnitDef| {
        let speed = opponent.base_movement;
        if air_duel || u.range < speed || speed == 0 {
            0
        } else {
            i64::from(u.range.saturating_sub(1).div_ceil(speed)) * ONE
        }
    };
    let free_a = if a.range > b.range { free(a, b) } else { 0 };
    let free_b = if free_a == 0 { free(b, a) } else { 0 };
    let turns_a = free_b + 100 * ONE / (hit_b + ret_b).max(1);
    let turns_b = free_a + 100 * ONE / (hit_a + ret_a).max(1);
    let value = if reverse {
        turns_a * ONE / turns_b
    } else {
        turns_b * ONE / turns_a
    };
    if candidate.domain == Domain::Air && known.anti_air > 0 {
        value + value.max(12 * i64::from(known.anti_air))
    } else if known.domain == Domain::Air && candidate.anti_air > 0 {
        (value - 12 * i64::from(candidate.anti_air)).max(0)
    } else {
        value
    }
}

#[test]
fn compiled_scores_preserve_both_directions_in_unit_id_order() {
    let rules = crate::stock_rules();
    for known in &rules.units {
        for candidate in &rules.units {
            assert_eq!(
                rules.neutral_efficiency(known.kind, candidate.kind),
                against(known, candidate),
                "{:?} against {:?}",
                known.kind,
                candidate.kind,
            );
        }
    }
}
