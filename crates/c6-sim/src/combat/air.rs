//! Basing, fighter patrols and air defense shared by previews and attacks.
use crate::modifiers;
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, DistrictRole, Domain, UnitClass};
use c6_state::{GameState, StandingOrder, Unit, WorldMut, air::Base};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Rebase { unit: UnitId, base: Base },
    Patrol { unit: UnitId, plot: PlotId },
    Return { unit: UnitId },
}

pub struct Plan {
    order: Order,
    destination: PlotId,
}

pub fn available_base(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    base: Base,
) -> Option<PlotId> {
    let (plot, slots) = match base {
        Base::Center(id) => {
            let c = state.cities().get(id).filter(|c| c.owner == actor)?;
            (c.plot, 1)
        }
        Base::Aerodrome(id) => {
            let d = state.districts().get(id).filter(|d| {
                d.completed && !d.pillaged && rules.district(d.kind).role == DistrictRole::Aerodrome
            })?;
            let c = state.cities().get(d.city).filter(|c| c.owner == actor)?;
            let extra: i32 = c
                .buildings
                .iter_ones()
                .filter(|&i| !c.pillaged_buildings.contains(i))
                .map(|i| i32::from(rules.buildings[i].air_slots))
                .sum();
            (d.plot, 4 + extra)
        }
        Base::Carrier(id) => {
            let u = state.units().get(id).filter(|u| u.owner == actor)?;
            let def = rules.unit(u.kind);
            if def.air_slots == 0 {
                return None;
            }
            (
                u.plot,
                i32::from(def.air_slots)
                    + modifiers::unit_bonus(rules, state, u, Channel::AirSlots),
            )
        }
    };
    let used = state.flights().iter().filter(|f| f.base == base).count() as i32;
    (used < slots).then_some(plot)
}

pub fn production_base(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
) -> Option<(Base, PlotId)> {
    let c = state.cities().get(city)?;
    c.districts
        .iter()
        .copied()
        .map(Base::Aerodrome)
        .chain([Base::Center(city)])
        .find_map(|b| available_base(rules, state, c.owner, b).map(|p| (b, p)))
}

pub fn prepare(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<Plan, &'static str> {
    let id = match order {
        Order::Rebase { unit, .. } | Order::Patrol { unit, .. } | Order::Return { unit } => unit,
    };
    let u = state
        .units()
        .get(id)
        .filter(|u| u.owner == actor)
        .ok_or("unavailable aircraft")?;
    let def = rules.unit(u.kind);
    if def.domain != Domain::Air || u.movement.is_zero() || u.acted_this_turn {
        return Err("aircraft unavailable");
    }
    let range = u32::from(def.range);
    let (destination, limit) = match order {
        Order::Rebase { base, .. } => {
            if state.flight(id).is_some_and(|f| f.base == base) {
                return Err("already at base");
            }
            (
                available_base(rules, state, actor, base).ok_or("no available slot")?,
                range * 2,
            )
        }
        Order::Patrol { plot, .. } => {
            if def.class != UnitClass::AirFighter
                || state.flight(id).is_none()
                || plot.index() >= state.board().plot_count()
            {
                return Err("invalid patrol");
            }
            if !crate::movement::can_enter_territory(state, actor, state.board().owner(plot)) {
                return Err("closed borders");
            }
            (plot, range)
        }
        Order::Return { .. } => {
            state
                .flight(id)
                .and_then(|f| f.patrol)
                .ok_or("not on patrol")?;
            (u.plot, 0)
        }
    };
    if state.board().geometry().distance(u.plot, destination) > limit {
        return Err("out of range");
    }
    Ok(Plan { order, destination })
}

pub(crate) fn apply(world: &mut WorldMut<'_>, plan: Plan) {
    let unit = match plan.order {
        Order::Rebase { unit, base } => {
            world.move_unit(unit, plan.destination);
            world.base_aircraft(unit, base);
            unit
        }
        Order::Patrol { unit, plot } => {
            world.patrol(unit, Some(plot));
            unit
        }
        Order::Return { unit } => {
            world.patrol(unit, None);
            unit
        }
    };
    world.edit_unit(unit, |u| {
        u.acted_this_turn = true;
        u.movement = MovementPoints::ZERO;
        u.attacks_remaining = 0;
        u.standing_order = StandingOrder::None;
    });
}

#[derive(Clone, Copy, Debug)]
pub struct Interceptor {
    pub unit: UnitId,
    pub strength: i32,
}

pub(super) fn intercept(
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
