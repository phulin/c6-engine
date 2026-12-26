//! Religious combat uses the normal damage rolls and an independent strength stat.
use super::{health_penalty, modifiers};
use c6_core::{CityId, EntityId, UnitId};
use c6_rules::{Channel, CompiledRules};
use c6_state::{GameState, Unit, WorldMut};

pub(super) fn strength(rules: &CompiledRules, state: &GameState, unit: &Unit) -> i32 {
    let base = rules.unit(unit.kind).religious_strength as i32;
    let local = match (unit.religion, state.city_at_plot(unit.plot)) {
        (Some(id), Some((city, _)))
            if state
                .religions()
                .get(id)
                .is_some_and(|r| r.holy_city == city) =>
        {
            15
        }
        (Some(id), Some((_, city))) if city.majority_religion() == Some(id) => 5,
        _ => 0,
    };
    let congress = if unit
        .religion
        .is_some_and(|id| state.congress().world_religion(id) == Some(true))
        && state
            .players()
            .get(unit.owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::Major)
    {
        10
    } else {
        0
    };
    (base
        + congress
        + local
        + health_penalty(unit.hp, Unit::MAX_HP)
        + modifiers::unit_bonus(rules, state, unit, Channel::TheologicalStrength))
    .max(1)
}

pub(super) fn victory(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    winner: UnitId,
    loser: UnitId,
) {
    let Some(gain) = world.state().units().get(winner).and_then(|u| u.religion) else {
        return;
    };
    let Some(loser) = world.state().units().get(loser).copied() else {
        return;
    };
    if modifiers::has_ability(rules, world.state(), &loser, c6_rules::RuleFlag::Martyr) {
        crate::progression::works::relic(rules, world, loser.owner, loser.id);
    }
    impact(rules, world, Some(gain), &loser);
}

/// ApplyReligiousCombatImpact uses the same six-hex disk for both
/// outcomes. Condemnation only removes pressure and never awards a relic.
pub(super) fn impact(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    gain: Option<c6_core::ReligionId>,
    loser: &Unit,
) {
    let Some(loss) = loser.religion else { return };
    let amount = if gain.is_some() { 250 } else { 125 };
    let center = loser.plot;
    let protected = modifiers::has_ability(
        rules,
        world.state(),
        loser,
        c6_rules::RuleFlag::MonasticIsolation,
    );
    if protected && gain.is_none() {
        return;
    }
    for i in 0..world.state().cities().slot_count() {
        let id = CityId::from_index(i);
        let Some(city) = world.state().cities().get(id) else {
            continue;
        };
        if world.state().board().geometry().distance(center, city.plot) > 6 {
            continue;
        }
        // Pressure loss can initiate a third religion before the victor's gain.
        if !protected {
            world.edit_city(id, |c| c.remove_pressure_q8(loss, amount * 256));
            crate::progression::religion::benefits::check_conversion(rules, world, id);
        }
        if let Some(gain) = gain {
            world.edit_city(id, |c| c.add_religion_pressure(gain, amount));
            crate::progression::religion::benefits::check_conversion(rules, world, id);
        }
    }
}
