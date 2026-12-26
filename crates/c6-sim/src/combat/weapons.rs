//! Delivery and blast resolution are separate. An intercepted device
//! costs a weapon but causes no fallout.
mod blast;
mod delivery;
use super::air;
use crate::{SimRuntime, diplomacy, modifiers};
use c6_core::{PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, Device, Domain, RuleFlag};
use c6_state::{GameState, Player, Unit, WorldMut};
pub use delivery::{Forecast, forecast};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Launcher {
    Unit(UnitId),
    Silo(PlotId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strike {
    pub device: Device,
    pub launcher: Launcher,
    pub target: PlotId,
}

pub fn maintenance(p: &Player) -> i32 {
    [Device::Nuclear, Device::Thermonuclear]
        .into_iter()
        .map(|d| i32::from(p.arsenal.weapons[d as usize]) * d.upkeep())
        .sum()
}

fn required_hp(rules: &CompiledRules, state: &GameState, unit: &Unit) -> i32 {
    if rules.unit(unit.kind).flags.advanced_pillaging
        || modifiers::has_ability(rules, state, unit, RuleFlag::AdvancedPillaging)
    {
        1
    } else {
        50
    }
}

pub fn validate(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
) -> Result<(), &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    if p.arsenal.weapons[strike.device as usize] == 0 {
        return Err("no device available");
    }
    let b = state.board();
    if strike.target.index() >= b.plot_count() || !p.discovered.contains(strike.target.index()) {
        return Err("target is not revealed");
    }
    let (origin, range) = match strike.launcher {
        Launcher::Unit(id) => {
            let unit = state
                .units()
                .get(id)
                .filter(|u| u.owner == actor)
                .ok_or("unavailable launcher")?;
            let def = rules.unit(unit.kind);
            if !def.flags.wmd_capable || !def.is_combat() {
                return Err("incompatible launcher");
            }
            if i32::from(unit.hp) < required_hp(rules, state, unit) {
                return Err("launcher too damaged");
            }
            if def.domain == Domain::Air {
                if state.flight(id).is_none() {
                    return Err("aircraft needs a base");
                }
                (
                    air::position(rules, state, unit),
                    super::attack_range(rules, state, unit, AttackMode::Bombard),
                )
            } else {
                (unit.plot, strike.device.range())
            }
        }
        Launcher::Silo(plot) => {
            if plot.index() >= b.plot_count()
                || b.owner(plot) != Some(actor)
                || b.is_improvement_pillaged(plot)
                || !b
                    .improvement(plot)
                    .is_some_and(|k| rules.improvement(k).silo)
                || !b
                    .city_owner(plot)
                    .and_then(|id| state.cities().get(id))
                    .is_some_and(|c| c.owner == actor)
            {
                return Err("silo unavailable");
            }
            (plot, strike.device.range())
        }
    };
    let distance = b.geometry().distance(origin, strike.target);
    if distance <= strike.device.radius() || distance > range {
        return Err("target outside launch range");
    }
    // XP2 checks only the center and the perimeter. The eventual blast
    // also reaches the intervening ring of a thermonuclear device.
    let can_hit = |owner| {
        owner == actor
            || state.is_at_war(actor, owner)
            || diplomacy::can_declare_war_with_cause(
                rules,
                ids,
                state,
                actor,
                owner,
                c6_state::diplomacy::WarCause::Surprise,
            )
    };
    for (plot, dist) in b
        .geometry()
        .in_radius(strike.target, strike.device.radius())
    {
        if dist != 0 && dist != strike.device.radius() {
            continue;
        }
        let occupants = runtime
            .units_at(plot)
            .filter_map(|id| state.units().get(id))
            .filter(|u| {
                rules.unit(u.kind).on_primary_layer() && air::position(rules, state, u) == plot
            });
        let patrols = state
            .flights()
            .iter()
            .filter(|f| f.patrol == Some(plot))
            .filter_map(|f| state.units().get(f.unit));
        if b.owner(plot).is_some_and(|owner| !can_hit(owner))
            || occupants.chain(patrols).any(|u| !can_hit(u.owner))
        {
            return Err("strike would violate diplomatic restrictions");
        }
    }
    Ok(())
}

pub(crate) fn apply(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    world: &mut WorldMut<'_>,
    rt: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
    events: &mut Vec<crate::GameEvent>,
) -> bool {
    let battle = crate::diplomacy::weariness::Battle::weapon(world.state(), actor, strike);
    let result = delivery::resolve(rules, world, rt, actor, strike);
    if !result.intercepted {
        blast::detonate(rules, ids, world, actor, strike, events);
    }
    if let Some(b) = battle {
        b.apply(rules, world, result.launcher_destroyed, false);
    }
    result.intercepted
}

pub(crate) fn expose(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    if !world.state().has_fallout() {
        return;
    }
    let Some(p) = world
        .state()
        .players()
        .get(actor)
        .filter(|p| p.kind != c6_state::PlayerKind::Barbarian)
    else {
        return;
    };
    for id in p.units.clone() {
        let Some(u) = world.state().units().get(id) else {
            continue;
        };
        if world
            .state()
            .fallout(air::position(rules, world.state(), u))
            > 0
        {
            blast::damage(world, id, 50, rules.unit(u.kind).fallout_resistance);
        }
    }
}
