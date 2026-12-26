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

/// Patrols keep their base link but attack and defend at the deployed plot.
pub fn position(rules: &CompiledRules, state: &GameState, u: &Unit) -> PlotId {
    if rules.unit(u.kind).domain == Domain::Air {
        state.flight(u.id).and_then(|f| f.patrol).unwrap_or(u.plot)
    } else {
        u.plot
    }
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
            let board = state.board();
            let moves = crate::movement::max_movement(rules, state, id).q8() / 256;
            if !state
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(plot.index())
                || !(board.is_passable_land(plot) || board.is_navigable_water(plot))
                || board.geometry().distance(position(rules, state, u), plot) > moves
                || board
                    .owner(plot)
                    .is_some_and(|p| p != actor && !state.diplomacy().get(actor, p).alliance)
                || state.units().iter().any(|(other, v)| {
                    other != id
                        && (v.owner != actor || rules.unit(v.kind).formation == def.formation)
                        && position(rules, state, v) == plot
                })
            {
                return Err("invalid deployment site");
            }
            // A redeployment must also remain in reach of the parent base.
            (plot, moves)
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

mod defense;
pub use defense::Defense;
pub(super) use defense::{
    anti_air_strength, choose_defense, combat_base, pillage, support_bonus, target,
};
mod strike;
pub(super) use strike::{Exchange, simulate, support_exchange};

pub(super) fn required_hp(rules: &CompiledRules, state: &GameState, unit: &Unit) -> i32 {
    if rules.unit(unit.kind).flags.advanced_pillaging
        || modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::AdvancedPillaging)
    {
        1
    } else {
        50
    }
}
