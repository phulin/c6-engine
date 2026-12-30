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
    Ok(simulate(rules, state, rt, strike, None, || COMBAT_FORECAST_ROLL).0)
}

/// Visible defenses and losses among the issuer's own units at average rolls.
/// A disabled land base is resolved on activation, while a sunk carrier
/// immediately takes its deployed patrols with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projection {
    pub delivery: Forecast,
    pub defense: air::Defense,
    pub interceptor_damage: i32,
    pub losses: Vec<UnitId>,
}

pub fn project(
    r: &CompiledRules,
    ids: c6_rules::StockIds,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
) -> Option<Projection> {
    check_range(r, s, rt, actor, strike).ok()?;
    let b = s.board();
    let p = s.players().get(actor)?;
    if !b
        .geometry()
        .in_radius(strike.target, strike.device.radius())
        .all(|(tile, _)| p.visible.contains(tile.index()))
    {
        return None;
    }
    permitted(r, ids, s, rt, actor, strike, true).ok()?;
    let observer = air::Projection {
        viewer: actor,
        primary: UnitId::NONE,
    };
    let (delivery, defense, exchange) =
        simulate(r, s, rt, strike, Some(observer), || COMBAT_FORECAST_ROLL);
    let mut losses = Vec::new();
    if delivery.launcher_destroyed
        && let Launcher::Unit(id) = strike.launcher
    {
        losses.push(id);
    }
    if !delivery.intercepted {
        for id in p.units_in_slot_order() {
            let u = s.units().get(id)?;
            if b.geometry().distance(u.plot, strike.target) <= strike.device.radius()
                && u.hp <= blast::hits(100, r.unit(u.kind).blast_resistance)
            {
                losses.push(id);
            }
        }
        for flight in s.flights() {
            if let crate::state::air::Base::Carrier(id) = flight.base
                && losses.contains(&id)
                && !losses.contains(&flight.unit)
                && s.units().get(flight.unit)?.owner == actor
            {
                losses.push(flight.unit);
            }
        }
    }
    Some(Projection {
        delivery,
        defense,
        interceptor_damage: exchange.interceptor_damage,
        losses,
    })
}

fn simulate(
    rules: &CompiledRules,
    state: &GameState,
    rt: &SimRuntime,
    strike: Strike,
    projection: Option<air::Projection>,
    mut roll: impl FnMut() -> i32,
) -> (Forecast, air::Defense, air::Exchange) {
    let source = match strike.launcher {
        Launcher::Unit(id) => CombatTarget::Unit(id),
        Launcher::Silo(plot) => CombatTarget::City(state.board().city_owner(plot).unwrap()),
    };
    let target = strike.target;
    let support = air::select(rules, state, rt, source, target, None, projection);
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
            projection,
            roll,
        )
    } else if let Some(id) = support.anti_air {
        let (origin, attack) = match source {
            CombatTarget::Unit(uid) => {
                let origin = unit.unwrap().plot;
                let attack = strength::observed_strength_q8(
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
                    projection,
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
        let defense = strength::observed_strength_q8(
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
            projection,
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

    actor: PlayerId,
    strike: Strike,
) -> Forecast {
    let mut rng = world.state().rng().gameplay;
    let (result, support, exchange) =
        simulate(rules, world.state(), world.runtime(), strike, None, || {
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
