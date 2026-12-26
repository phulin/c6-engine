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
    (base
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
    let winner = world.state().units().get(winner).unwrap();
    let loser = world.state().units().get(loser).unwrap();
    let (Some(gain), Some(loss)) = (winner.religion, loser.religion) else {
        return;
    };
    let center = loser.plot;
    let protected = modifiers::has_ability(
        rules,
        world.state(),
        loser,
        c6_rules::RuleFlag::MonasticIsolation,
    );
    if modifiers::has_ability(rules, world.state(), loser, c6_rules::RuleFlag::Martyr) {
        crate::progression::works::relic(rules, world, loser.owner, loser.id);
    }
    for i in 0..world.state().cities().slot_count() {
        let id = CityId::from_index(i);
        let Some(city) = world.state().cities().get(id) else {
            continue;
        };
        if world.state().board().geometry().distance(center, city.plot) > 6 {
            continue;
        }
        world.edit_city(id, |c| {
            for (rel, n) in &mut c.religion_pressure {
                if !protected && *rel == loss {
                    *n = (*n - 250).max(0);
                }
            }
            c.religion_pressure.retain(|&(_, n)| n > 0);
            c.add_religion_pressure(gain, 250);
        });
        crate::progression::religion::benefits::check_conversion(rules, world, id);
    }
}
