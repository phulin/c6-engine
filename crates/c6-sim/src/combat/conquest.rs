//! XP2 melee overkill, city-center destruction and transfer.
use crate::{SimRuntime, economy, lifecycle::ownership};
use c6_core::{CityId, UnitId};
use c6_rules::{CompiledRules, Domain};
use c6_state::{PendingCapture, PlayerKind, WorldMut};

/// Compare overkill before applying the non-major raze protection.
/// A tie favors the attacker.
pub(super) fn resolve_lethal(
    attack_hp: i16,
    defense_hp: i16,
    retaliation: &mut i32,
    damage: &mut i32,
) {
    let a = *retaliation - i32::from(attack_hp);
    let d = *damage - i32::from(defense_hp);
    if a >= 0 && d >= 0 {
        if a > d {
            *damage = i32::from(defense_hp) - 1;
        } else {
            *retaliation = i32::from(attack_hp) - 1;
        }
    }
}

pub(super) fn take_city(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    attacker: UnitId,
    city: CityId,
) -> Option<CityId> {
    let u = w.state().units().get(attacker)?;
    let owner = u.owner;
    let major = w.state().players().get(owner)?.kind == PlayerKind::Major;
    let advance = major || rules.unit(u.kind).domain != Domain::Sea;
    let c = w.state().cities().get(city)?;
    let plot = c.plot;
    let previous_owner = c.owner;
    let predecessor = if c.occupied {
        c.owner_before_occupation.unwrap_or(previous_owner)
    } else {
        previous_owner
    };
    for id in rt.units_at(plot) {
        if w.state().units().get(id).is_some_and(|g| g.owner != owner) {
            w.remove_unit(id);
        }
    }
    if major {
        ownership::transfer(rules, w, city, owner, 50);
        w.set_pending_capture(Some(PendingCapture {
            city,
            previous_owner,
        }));
        w.edit_city(city, |c| {
            c.owner_before_occupation = Some(predecessor);
            c.hp = (c.max_hp / 2).max(50);
            c.outer_hp = 0;
            c.population = c.population.saturating_sub(1).max(1);
        });
        economy::reassign_citizens(rules, w, city);
    } else {
        w.remove_city(city);
    }
    if advance {
        w.move_unit(attacker, plot);
        crate::visibility::scout_discoveries(rules, w, attacker);
    }
    major.then_some(city)
}

#[test]
fn district_and_unit_overkill_use_the_same_tie_break() {
    for (mut a, mut d, expected) in [
        (9, 10, (9, 10)),
        (10, 10, (9, 10)),
        (11, 10, (11, 9)),
        (10, 11, (9, 11)),
    ] {
        resolve_lethal(10, 10, &mut a, &mut d);
        assert_eq!((a, d), expected);
    }
}
