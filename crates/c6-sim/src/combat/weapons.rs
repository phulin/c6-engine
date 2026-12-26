//! Weapon projects produce a stockpile. Launchers consume it independently
//! of their normal attack, and fallout expires on round boundaries.
use super::{compute_damage, health_penalty};
use crate::SimRuntime;
use c6_core::{MovementPoints, PlayerId, PlotId, RouteTier, UnitId};
use c6_rules::{CompiledRules, Device, DistrictRole, Domain};
use c6_state::{GameState, Player, Unit, WorldMut};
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
    if !p.visible.contains(strike.target.index()) {
        return Err("target is not visible");
    }
    let (origin, range) = match strike.launcher {
        Launcher::Unit(id) => {
            let unit = state
                .units()
                .get(id)
                .filter(|u| u.owner == actor && u.attacks_remaining > 0 && !u.movement.is_zero())
                .ok_or("unavailable launcher")?;
            let def = rules.unit(unit.kind);
            if !def.flags.wmd_capable {
                return Err("incompatible launcher");
            }
            if def.domain == Domain::Air {
                if state.flight(id).is_none() {
                    return Err("aircraft needs a base");
                }
                (unit.plot, u32::from(def.range))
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
                || state.silo_fired(plot)
            {
                return Err("silo unavailable");
            }
            (plot, strike.device.range())
        }
    };
    let distance = b.geometry().distance(origin, strike.target);
    if distance == 0 || distance > range {
        return Err("target outside launch range");
    }
    for (plot, _) in b
        .geometry()
        .in_radius(strike.target, strike.device.radius())
    {
        if b.owner(plot)
            .into_iter()
            .chain(
                runtime
                    .units_at(plot)
                    .filter_map(|id| state.units().get(id).map(|u| u.owner)),
            )
            .any(|owner| owner != actor && !state.is_at_war(actor, owner))
        {
            return Err("declare war before striking foreign territory");
        }
    }
    Ok(())
}

pub(crate) fn apply(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    rt: &SimRuntime,
    actor: PlayerId,
    strike: Strike,
) -> bool {
    let battle = crate::diplomacy::weariness::Battle::weapon(world.state(), actor, strike);
    world.edit_arsenal(actor, |p| p.weapons[strike.device as usize] -= 1);
    match strike.launcher {
        Launcher::Silo(plot) => world.fire_silo(plot),
        Launcher::Unit(id) => {
            world.edit_unit(id, |u| {
                u.movement = MovementPoints::ZERO;
                u.attacks_remaining = 0;
                u.acted_this_turn = true;
            });
            let unit = *world.state().units().get(id).unwrap();
            let def = rules.unit(unit.kind);
            if def.domain == Domain::Air
                && let Some(i) = intercept(rules, world.state(), rt, &unit, strike.target)
            {
                let defense = i32::from(def.melee) + health_penalty(unit.hp, Unit::MAX_HP);
                let damage = compute_damage(
                    i.strength,
                    defense,
                    world.gameplay_rng().below(super::COMBAT_MAX_EXTRA_DAMAGE) as i32,
                    100,
                ) as i16;
                world.record_interception(i.unit);
                if damage >= unit.hp {
                    if let Some(b) = battle {
                        b.apply(rules, world, true, false);
                    }
                    world.remove_unit(id);
                    return true;
                }
                world.edit_unit(id, |u| u.hp -= damage);
            }
        }
    }
    if let Some(b) = battle {
        b.apply(rules, world, false, false);
    }
    let plots: Vec<_> = world
        .state()
        .board()
        .geometry()
        .in_radius(strike.target, strike.device.radius())
        .map(|(p, _)| p)
        .collect();
    let mut victims = c6_core::BitMask64::EMPTY;
    for plot in plots {
        if let Some(owner) = world.state().board().owner(plot)
            && owner != actor
        {
            victims.insert(owner.index());
        }
        for id in rt.units_at(plot) {
            if let Some(u) = world.remove_unit(id)
                && u.owner != actor
            {
                victims.insert(u.owner.index());
            }
        }
        if let Some((city, _)) = world.state().city_at_plot(plot) {
            crate::progression::religion::benefits::change(rules, world, city, |c| {
                c.population = (c.population / 2).max(1);
                c.hp = 0;
                c.outer_hp = 0;
                c.worked_plots.clear();
            });
        }
        if let Some(id) = world.state().board().district(plot) {
            let d = world.state().districts().get(id).unwrap();
            let (city, kind) = (d.city, d.kind);
            let buildings: Vec<_> = world
                .state()
                .cities()
                .get(city)
                .unwrap()
                .buildings
                .iter_ones()
                .map(|i| &rules.buildings[i])
                .filter(|b| b.district == kind && !b.palace)
                .map(|b| b.kind)
                .collect();
            for k in buildings {
                world.pillage_building(city, k);
            }
            if rules.district(kind).role != DistrictRole::Center {
                world.edit_district(id, |d| d.pillaged = true);
                crate::economy::queue::prioritize_repair(rules, world, city, id);
            }
        }
        if world.state().board().improvement(plot).is_some() {
            world.set_improvement_pillaged(plot, true);
        }
        world.set_route(plot, RouteTier::None);
        world.remove_camp(rules, plot);
        let duration = strike.device.duration().max(world.state().fallout(plot));
        world.set_fallout(plot, duration);
    }
    for i in victims.iter_ones() {
        world.add_grievances(actor, PlayerId::new(i as u32), 200);
    }
    false
}

pub(crate) fn expose(world: &mut WorldMut<'_>, actor: PlayerId) {
    if !world.state().has_fallout() {
        return;
    }
    let Some(p) = world.state().players().get(actor) else {
        return;
    };
    let units = p.units.clone();
    for id in units {
        let Some(u) = world.state().units().get(id) else {
            continue;
        };
        if world.state().fallout(u.plot) == 0 {
            continue;
        }
        if u.hp <= 50 {
            world.remove_unit(id);
        } else {
            world.edit_unit(id, |u| u.hp -= 50);
        }
    }
}

// Nuclear delivery has its own combat procedure.
#[derive(Clone, Copy, Debug)]
struct Interceptor {
    pub unit: UnitId,
    pub strength: i32,
}

fn intercept(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &crate::SimRuntime,
    attacker: &Unit,
    target: PlotId,
) -> Option<Interceptor> {
    let geom = state.board().geometry();
    let hostile = |id| {
        state
            .units()
            .get(id)
            .filter(|u| state.is_at_war(attacker.owner, u.owner) && !u.embarked)
    };
    let batteries = geom
        .in_radius(target, 1)
        .flat_map(|(p, _)| runtime.units_at(p))
        .filter_map(|id| {
            let u = hostile(id)?;
            let aa = rules.unit(u.kind).anti_air;
            (aa > 0).then(|| Interceptor {
                unit: id,
                strength: i32::from(aa) + super::health_penalty(u.hp, Unit::MAX_HP),
            })
        });
    let patrols = state.flights().iter().filter_map(|f| {
        if f.last_intercept == Some(state.turn()) || geom.distance(f.patrol?, target) > 1 {
            return None;
        }
        let u = hostile(f.unit)?;
        Some(Interceptor {
            unit: f.unit,
            strength: i32::from(rules.unit(u.kind).melee)
                + super::health_penalty(u.hp, Unit::MAX_HP),
        })
    });
    batteries
        .chain(patrols)
        .max_by_key(|i| (i.strength, std::cmp::Reverse(i.unit)))
}
