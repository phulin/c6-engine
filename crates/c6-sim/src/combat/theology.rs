//! Religious combat uses the normal damage rolls and an independent strength stat.
use super::{health_penalty, modifiers};
use c6_core::{CityId, EntityId, UnitId};
use c6_rules::{Channel, CompiledRules};
use c6_state::{GameState, Unit, WorldMut};

pub(super) fn strength(
    rules: &CompiledRules,
    state: &GameState,
    unit: &Unit,
    defender_plot: c6_core::PlotId,
) -> i32 {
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
    // Grand Inquisitor checks the owning city's majority on the defense
    // plot for both sides of a theological battle.
    let city_bonus = state
        .board()
        .city_owner(defender_plot)
        .and_then(|id| {
            let city = state.cities().get(id)?;
            (city.majority_religion()? == unit.religion?).then(|| {
                modifiers::sum_i32(
                    rules,
                    state,
                    c6_rules::TargetKind::City,
                    Channel::TheologicalStrength,
                    &modifiers::EvalContext::for_city(city.owner, id),
                )
            })
        })
        .unwrap_or_default();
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
        + city_bonus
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
    mode: c6_rules::AttackMode,
) {
    use c6_rules::{AttackMode, RuleFlag};
    let s = world.state();
    let (Some(victor), Some(loser)) = (s.units().get(winner), s.units().get(loser).copied()) else {
        return;
    };
    if mode != AttackMode::Theological
        && !modifiers::has_ability(rules, s, victor, RuleFlag::LandVictorySpread)
    {
        return;
    }
    if !s.players().get(loser.owner).is_some_and(|p| {
        matches!(
            p.kind,
            c6_state::PlayerKind::Major | c6_state::PlayerKind::CityState
        )
    }) {
        return;
    }
    let Some(player) = s.players().get(victor.owner) else {
        return;
    };
    let gain = victor
        .religion
        .or(player.religion)
        .or_else(|| crate::progression::culture::majority_religion(s, player));
    // Post-combat effects precede any advance into the defender's hex.
    let center = victor.plot;
    if mode == AttackMode::Theological && modifiers::has_ability(rules, s, &loser, RuleFlag::Martyr)
    {
        crate::progression::works::relic(rules, world, loser.owner, loser.id);
    }
    spread(rules, world, gain, &loser, center, 250);
}

pub(super) fn condemn(rules: &CompiledRules, world: &mut WorldMut<'_>, loser: &Unit) {
    spread(rules, world, None, loser, loser.plot, 125);
}

fn spread(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    gain: Option<c6_core::ReligionId>,
    loser: &Unit,
    center: c6_core::PlotId,
    amount: i32,
) {
    let loss = loser.religion.filter(|_| {
        !modifiers::has_ability(
            rules,
            world.state(),
            loser,
            c6_rules::RuleFlag::MonasticIsolation,
        )
    });
    if loss.is_none() && gain.is_none() {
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
        use crate::progression::religion::benefits::{combat_pressure_allowed, protected_religion};
        let protected = protected_religion(world.state(), city);
        let gain = gain.filter(|&faith| combat_pressure_allowed(world.state(), city, faith));
        // Pressure loss can initiate a third religion before the victor's gain.
        if let Some(loss) = loss.filter(|&faith| Some(faith) != protected) {
            crate::progression::religion::benefits::change(rules, world, id, |c| {
                c.remove_pressure_q8(loss, amount * 256)
            });
        }
        if let Some(gain) = gain {
            crate::progression::religion::benefits::change(rules, world, id, |c| {
                c.add_religion_pressure(gain, amount)
            });
        }
    }
}
