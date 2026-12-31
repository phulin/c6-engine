//! Forced retreat follows a surviving melee exchange. The reroll only
//! happens when the straight destination exists and all three plots fail.
use super::{AttackPlan, COMBAT_MAX_EXTRA_DAMAGE, CombatForecast, compute_damage};
use crate::WorldMut;
use crate::movement::{capture, placement};
use crate::state::Unit;
use c6_core::{EntityId, UnitId};

pub(super) fn resolve(
    w: &mut WorldMut<'_>,
    plan: AttackPlan,
    id: UnitId,
    exchange: &mut CombatForecast,
) {
    if exchange.defender_damage <= exchange.attacker_damage {
        return;
    }
    let s = w.state();
    let a = s.units().get(plan.attacker).unwrap();
    let d = s.units().get(id).unwrap();
    let g = s.board().geometry();
    let Some(direction) = g.direction_between(d.plot, a.plot) else {
        return;
    };
    let away = direction.opposite() as usize;
    let ring = g.neighbors_raw(d.plot);
    if ring[away].into_option().is_none() {
        return;
    }
    if let Some(to) = placement::retreat(
        w.as_world(),
        d,
        [ring[away], ring[(away + 1) % 6], ring[(away + 5) % 6]],
    ) {
        placement::relocate(w, id, to);
        placement::relocate(w, plan.attacker, plan.target_plot);
        capture::clear(w, plan.attacker, plan.target_plot);
        return;
    }
    // Applying the difference to the original hit is equivalent to
    // replacing its damage. Retaliation keeps its first roll.
    let roll = w.draw_gameplay(COMBAT_MAX_EXTRA_DAMAGE) as i32;
    let damage = compute_damage(
        exchange.attacker_strength + 10,
        exchange.defender_strength,
        roll,
        Unit::MAX_HP as i32,
    );
    w.damage_unit(id, (damage - exchange.defender_damage) as i16);
    exchange.defender_damage = damage;
}
