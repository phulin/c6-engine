//! Forced retreat follows a surviving melee exchange. The reroll only
//! happens when the straight destination exists and all three plots fail.
use super::{AttackPlan, COMBAT_MAX_EXTRA_DAMAGE, CombatForecast, CombatTarget, compute_damage};
use crate::{
    SimRuntime,
    movement::{capture, placement},
};
use c6_core::{EntityId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules};
use c6_state::{Unit, WorldMut};

pub(super) fn prepare(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    plan: AttackPlan,
    exchange: &mut CombatForecast,
) -> Option<(UnitId, PlotId)> {
    let CombatTarget::Unit(id) = plan.target else {
        return None;
    };
    if plan.mode != AttackMode::Melee || exchange.defender_damage <= exchange.attacker_damage {
        return None;
    }
    let s = w.state();
    let a = s.units().get(plan.attacker)?;
    if !r.unit(a.kind).flags.force_retreat || exchange.attacker_damage >= i32::from(a.hp) {
        return None;
    }
    let d = s.units().get(id)?;
    if !r.unit(d.kind).is_combat() || exchange.defender_damage >= i32::from(d.hp) {
        return None;
    }
    let g = s.board().geometry();
    let away = g.direction_between(d.plot, a.plot)?.opposite() as usize;
    let ring = g.neighbors_raw(d.plot);
    ring[away].into_option()?;
    if let Some(to) = placement::retreat(
        r,
        s,
        rt,
        d,
        [ring[away], ring[(away + 1) % 6], ring[(away + 5) % 6]],
    ) {
        return Some((id, to));
    }
    // Applying the difference to the original hit is equivalent to
    // replacing its damage. Retaliation keeps its first roll.
    let roll = w.gameplay_rng().below(COMBAT_MAX_EXTRA_DAMAGE) as i32;
    exchange.defender_damage = compute_damage(
        exchange.attacker_strength + 10,
        exchange.defender_strength,
        roll,
        Unit::MAX_HP as i32,
    );
    None
}

pub(super) fn resolve(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    plan: AttackPlan,
    defender: UnitId,
    to: PlotId,
) {
    placement::relocate(r, w, defender, to);
    placement::relocate(r, w, plan.attacker, plan.target_plot);
    capture::clear(r, w, rt, plan.attacker, plan.target_plot);
}
