//! Ranged strikes from cities and defensible districts share targeting and damage.
use super::{
    COMBAT_FORECAST_ROLL, COMBAT_MAX_EXTRA_DAMAGE, CombatError, CombatForecast, CombatOutcome,
    CombatTarget, city_strike_strength, compute_damage, evaluate_unit_strength,
};
use crate::SimRuntime;
use c6_core::{CityId, DistrictId, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, DistrictRole};
use c6_state::{GameState, Unit, WorldMut};

#[derive(Clone, Copy, Debug)]
pub enum Site {
    City(CityId),
    District(DistrictId),
}

#[derive(Clone, Copy, Debug)]
pub struct StrikePlan {
    site: Site,
    city: CityId,
    plot: PlotId,
    pub target: UnitId,
}

pub fn origin(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    site: Site,
) -> Option<(CityId, PlotId)> {
    origin_for(rules, state, actor, site, false)
}

pub(crate) fn origin_for(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    site: Site,
    next: bool,
) -> Option<(CityId, PlotId)> {
    match site {
        Site::City(id) => {
            let c = state.cities().get(id)?;
            (c.owner == actor && c.outer_max_hp > 0 && (next || !c.ranged_attack_used))
                .then_some((id, c.plot))
        }
        Site::District(id) => {
            let d = state.districts().get(id)?;
            let c = state.cities().get(d.city)?;
            let def = rules.district(d.kind);
            (c.owner == actor
                && c.outer_max_hp > 0
                && def.defensible
                && def.role != DistrictRole::Center
                && d.completed
                && !d.pillaged
                && d.hp > 0
                && (next || d.last_strike_turn != Some(state.turn())))
            .then_some((d.city, d.plot))
        }
    }
}

pub fn prepare(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    site: Site,
    target: UnitId,
) -> Result<StrikePlan, CombatError> {
    let (city, plot) = origin(rules, state, actor, site).ok_or(CombatError::CityCannotStrike)?;
    let defender = state
        .units()
        .get(target)
        .ok_or(CombatError::NoValidTarget)?;
    let p = state
        .players()
        .get(actor)
        .ok_or(CombatError::CityCannotStrike)?;
    if !crate::visibility::sees_unit(rules, state, p, defender) {
        return Err(CombatError::NotVisible);
    }
    if !state.is_at_war(actor, defender.owner) {
        return Err(CombatError::NotAtWar);
    }
    if rules.unit(defender.kind).domain == c6_rules::Domain::Air
        || !rules.unit(defender.kind).is_combat()
    {
        return Err(CombatError::NoValidTarget);
    }
    if !(1..=2).contains(&state.board().geometry().distance(plot, defender.plot)) {
        return Err(CombatError::OutOfRange);
    }
    if !crate::visibility::clear_shot(rules, state, p, plot, defender.plot, None) {
        return Err(CombatError::CannotAttack);
    }
    Ok(StrikePlan {
        site,
        city,
        plot,
        target,
    })
}

fn numbers(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: StrikePlan,
    roll: i32,
) -> CombatForecast {
    let defender = state.units().get(plan.target).unwrap();
    let atk = city_strike_strength(rules, state, plan.city);
    let def = evaluate_unit_strength(
        rules,
        state,
        runtime,
        plan.target,
        false,
        AttackMode::Ranged,
        Some(CombatTarget::City(plan.city)),
        plan.plot,
        defender.plot,
    );
    CombatForecast {
        pillaged: false,
        attacker_strength: atk,
        defender_strength: def,
        defender_damage: compute_damage(atk, def, roll, Unit::MAX_HP as i32),
        attacker_damage: 0,
        wall_damage: 0,
    }
}

pub fn forecast(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    plan: StrikePlan,
) -> CombatForecast {
    numbers(rules, state, runtime, plan, COMBAT_FORECAST_ROLL)
}

pub(crate) fn apply(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    plan: StrikePlan,
) -> CombatOutcome {
    let roll = world.gameplay_rng().below(COMBAT_MAX_EXTRA_DAMAGE) as i32;
    let result = numbers(rules, world.state(), runtime, plan, roll);
    let turn = world.state().turn();
    match plan.site {
        Site::City(id) => world.edit_city(id, |c| c.ranged_attack_used = true),
        Site::District(id) => world.edit_district(id, |d| d.last_strike_turn = Some(turn)),
    }
    world.edit_unit(plan.target, |u| {
        u.hp = u.hp.saturating_sub(result.defender_damage as i16)
    });
    let killed = world
        .state()
        .units()
        .get(plan.target)
        .is_some_and(|u| u.hp <= 0);
    if let Some(battle) =
        crate::diplomacy::weariness::Battle::strike(world.state(), plan.city, plan.target)
    {
        battle.apply(rules, world, false, killed);
    }
    if let Some(unit) = world.state().units().get(plan.target) {
        crate::progression::archaeology::battle(
            world,
            world.state().cities().get(plan.city).unwrap().owner,
            unit.owner,
            unit.plot,
            killed,
        );
    }
    if killed {
        let owner = world.state().cities().get(plan.city).unwrap().owner;
        crate::progression::ages::quests::kill(rules, world, owner, None, plan.target);
        world.remove_unit(plan.target);
    }
    CombatOutcome {
        claimed_village: false,
        attacker_strength: result.attacker_strength,
        defender_strength: result.defender_strength,
        defender_damage: result.defender_damage,
        attacker_damage: 0,
        wall_damage: 0,
        defender_killed: killed,
        attacker_killed: false,
        city_captured: None,
    }
}

pub fn apply_city_strike(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    actor: PlayerId,
    city_id: CityId,
    target_unit: UnitId,
) -> Result<CombatOutcome, CombatError> {
    let plan = prepare(
        rules,
        world.state(),
        actor,
        Site::City(city_id),
        target_unit,
    )?;
    Ok(apply(rules, world, runtime, plan))
}
