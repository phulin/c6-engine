//! Delivery and blast resolution are separate. An intercepted device
//! costs a weapon but causes no fallout.
mod blast;
mod delivery;
use super::air::{self, required_hp};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::{SimRuntime, diplomacy};
use c6_core::{PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, Device, Domain};
use c6_state::{GameState, Player, WorldMut};
pub use delivery::{Forecast, Projection, forecast, project};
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

pub fn validate(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
) -> Result<(), &'static str> {
    check_range(rules, state, runtime, actor, strike)?;
    permitted(rules, ids, state, runtime, actor, strike, false)
}

fn check_range(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
) -> Result<(), &'static str> {
    let (origin, range) = source(rules, state, runtime, actor, strike.launcher, strike.device)?;
    let b = state.board();
    if strike.target.index() >= b.plot_count()
        || !state
            .players()
            .get(actor)
            .unwrap()
            .discovered
            .contains(strike.target.index())
    {
        return Err("target is not revealed");
    }
    let distance = b.geometry().distance(origin, strike.target);
    if distance <= strike.device.radius() || distance > range {
        return Err("target outside launch range");
    }
    Ok(())
}

fn source(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    launcher: Launcher,
    device: Device,
) -> Result<(PlotId, u32), &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    if p.arsenal.weapons[device as usize] == 0 {
        return Err("no device available");
    }
    let b = state.board();
    let (origin, range) = match launcher {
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
                // WMDStrike checks range from the launcher itself. Like an
                // ordinary strike, it also works after a change of owner.
                (
                    air::position(rules, state, unit),
                    super::attack_range(rules, state, runtime, unit, AttackMode::Bombard),
                )
            } else {
                (unit.plot, device.range())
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
            (plot, device.range())
        }
    };
    Ok((origin, range))
}

/// Target highlights use the last surveyed borders in fog and only detected
/// occupants. Execution checks the actual map again, including hidden units.
pub fn projected_targets<'a>(
    rules: &'a CompiledRules,
    ids: c6_rules::StockIds,
    state: &'a GameState,
    runtime: &'a SimRuntime,
    actor: PlayerId,
    launcher: Launcher,
    device: Device,
) -> impl Iterator<Item = PlotId> + 'a {
    source(rules, state, runtime, actor, launcher, device)
        .into_iter()
        .flat_map(move |(origin, range)| {
            let p = state.players().get(actor).unwrap();
            state
                .board()
                .geometry()
                .in_radius(origin, range)
                .filter_map(move |(target, dist)| {
                    (dist > device.radius()
                        && p.discovered.contains(target.index())
                        && permitted(
                            rules,
                            ids,
                            state,
                            runtime,
                            actor,
                            Strike {
                                launcher,
                                device,
                                target,
                            },
                            true,
                        )
                        .is_ok())
                    .then_some(target)
                })
        })
}

fn permitted(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
    observed: bool,
) -> Result<(), &'static str> {
    let b = state.board();
    let p = state.players().get(actor).unwrap();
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
        let owner = if observed && !p.visible.contains(plot.index()) {
            p.discovered
                .contains(plot.index())
                .then(|| p.remembered[plot.index()].owner())
                .flatten()
        } else {
            b.owner(plot)
        };
        let mut occupants = runtime
            .units_at(plot)
            .filter_map(|id| state.units().get(id))
            .filter(|u| rules.unit(u.kind).on_primary_layer());
        if owner.is_some_and(|owner| !can_hit(owner))
            || occupants.any(|u| {
                (!observed || crate::visibility::sees_unit(rules, state, p, u)) && !can_hit(u.owner)
            })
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
    // The strike signal follows the attempt, including interception.
    gossip::notify(world, Gossip::Strike(strike.device), actor, None);
    result.intercepted
}

/// The owning player's end-turn pass checks exposure before healing.
pub(crate) fn expose(rules: &CompiledRules, world: &mut WorldMut<'_>, id: UnitId) {
    let unit = world.state().units().get(id).unwrap();
    let damage = fallout_damage(rules.unit(unit.kind));
    blast::damage(rules, world, id, damage);
}

pub fn fallout_damage(def: &c6_rules::UnitDef) -> i16 {
    blast::hits(50, def.fallout_resistance)
}
