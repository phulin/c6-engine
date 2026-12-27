use super::*;
use crate::combat::{
    COMBAT_FORECAST_ROLL, COMBAT_MAX_EXTRA_DAMAGE, CombatTarget, damage::damage_q8, strength,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Forecast {
    /// Incoming damage is applied to the payload alone for missile strikes.
    pub damage: i32,
    pub intercepted: bool,
    pub launcher_destroyed: bool,
}

pub fn forecast(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    state: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
) -> Result<Forecast, &'static str> {
    validate(rules, ids, state, rt, actor, strike)?;
    Ok(simulate(rules, state, rt, strike, || COMBAT_FORECAST_ROLL).0)
}

fn simulate(
    rules: &CompiledRules,
    state: &GameState,
    rt: &SimRuntime,
    strike: Strike,
    mut roll: impl FnMut() -> i32,
) -> (Forecast, air::Defense, air::Exchange) {
    let source = match strike.launcher {
        Launcher::Unit(id) => CombatTarget::Unit(id),
        Launcher::Silo(plot) => CombatTarget::City(state.board().city_owner(plot).unwrap()),
    };
    let target = strike.target;
    let support = air::choose_defense(rules, state, rt, source, target, None);
    let unit = match source {
        CombatTarget::Unit(id) => state.units().get(id),
        _ => None,
    };
    let (hp, min_hp) = unit.map_or((100, 50), |u| {
        (i32::from(u.hp), required_hp(rules, state, u))
    });
    let plane = unit.filter(|u| rules.unit(u.kind).domain == Domain::Air);
    let (damage, exchange) = if let Some(u) = plane {
        air::support_exchange(
            rules,
            state,
            rt,
            u,
            target,
            support,
            CombatTarget::Location(target),
            None,
            roll,
        )
    } else if let Some(id) = support.anti_air {
        let (origin, attack) = match source {
            CombatTarget::Unit(uid) => {
                let origin = unit.unwrap().plot;
                let attack = strength::unit_strength_q8(
                    rules,
                    state,
                    rt,
                    uid,
                    true,
                    AttackMode::Ranged,
                    Some(CombatTarget::Unit(id)),
                    origin,
                    target,
                    strength::StrengthRole::AgainstBattery,
                );
                (origin, attack)
            }
            CombatTarget::Location(_) | CombatTarget::District(_) => {
                unreachable!("invalid weapon source")
            }
            CombatTarget::City(cid) => {
                let city = state.cities().get(cid).unwrap();
                (
                    city.plot,
                    256 * strength::city_strike_strength(rules, state, cid),
                )
            }
        };
        let defense = strength::unit_strength_q8(
            rules,
            state,
            rt,
            id,
            false,
            AttackMode::Ranged,
            Some(source),
            origin,
            target,
            strength::StrengthRole::MissileDefense,
        );
        let damage = if attack == 0 {
            65
        } else {
            damage_q8(defense, attack, roll(), 100, 0)
        };
        (damage, air::Exchange::default())
    } else {
        (0, air::Exchange::default())
    };
    (
        Forecast {
            damage,
            intercepted: hp - damage < min_hp,
            launcher_destroyed: plane.is_some() && damage >= hp,
        },
        support,
        exchange,
    )
}

pub(super) fn resolve(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    rt: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
) -> Forecast {
    let mut rng = world.state().rng().gameplay;
    let (result, support, exchange) = simulate(rules, world.state(), rt, strike, || {
        rng.below(COMBAT_MAX_EXTRA_DAMAGE) as i32
    });
    *world.gameplay_rng() = rng;
    world.edit_arsenal(actor, |p| p.weapons[strike.device as usize] -= 1);
    match strike.launcher {
        Launcher::Silo(plot) => {
            if !world.state().silo_fired(plot) {
                world.fire_silo(plot)
            }
        }
        Launcher::Unit(id) => {
            exchange.apply_support(rules, world, id, support.interceptor, strike.target);
            crate::combat::spend_attack(rules, world, id);
            if result.launcher_destroyed {
                world.delay_unit_death(id);
            } else if rules
                .unit(world.state().units().get(id).unwrap().kind)
                .domain
                == Domain::Air
            {
                world.edit_unit(id, |u| {
                    u.hp -= result.damage as i16;
                });
                crate::combat::experience::award(
                    rules,
                    world,
                    id,
                    exchange.attacker_xp,
                    // Location resolution resets the defending player before
                    // awarding XP. Only conventional pillage supplies one.
                    None,
                    strike.target,
                );
            }
        }
    }
    result
}
