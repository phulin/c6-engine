//! Basing, fighter patrols and air defense shared by previews and attacks.
use crate::WorldMut;
use crate::modifiers;
use crate::state::{GameState, Unit, air::Base};
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, DistrictRole, Domain, UnitClass};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Rebase { unit: UnitId, base: Base },
    Patrol { unit: UnitId, plot: PlotId },
    Return { unit: UnitId },
}

/// Physical destination and reserved slot after a successful order.
/// Rebase operations specify a plot through the requested base. A
/// co-located district can take precedence over the named carrier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub unit: UnitId,
    pub base: Base,
    pub plot: PlotId,
    pub patrol: bool,
}

fn landing(s: &GameState, u: &Unit, plot: PlotId) -> Option<Placement> {
    // The placement pass takes the first receiver on the validated plot,
    // even when the order named another co-located base.
    let base = receiver(s, u, plot, None, true)?;
    Some(Placement {
        unit: u.id,
        base,
        plot,
        patrol: false,
    })
}

pub fn forecast_order(s: &GameState, actor: PlayerId, order: Order) -> Option<Placement> {
    prepare(s, actor, order, true).ok().flatten()
}

pub fn available_base(state: &GameState, actor: PlayerId, base: Base) -> Option<PlotId> {
    let plot = base_slot(state, actor, base, None)?;
    if !matches!(base, Base::Carrier(_)) && fields::occupied(state, actor, plot) {
        return None;
    }
    Some(plot)
}

/// Occupied and total air slots at the city's operational Aerodrome.
/// New production cannot use the separate city center base.
pub fn aerodrome_capacity(state: &GameState, city: CityId) -> Option<(i32, i32)> {
    capacity(state, city, false)
}

pub fn observed_aerodrome_capacity(state: &GameState, city: CityId) -> Option<(i32, i32)> {
    capacity(state, city, true)
}

fn capacity(state: &GameState, city: CityId, observed: bool) -> Option<(i32, i32)> {
    let c = state.cities().get(city)?;
    c.districts.iter().find_map(|&id| {
        let base = Base::Aerodrome(id);
        let (plot, slots) = base_capacity(state, c.owner, base, None)?;
        if state.fallout(plot) > 0 || fields::check_occupation(state, c.owner, plot, observed) {
            return None;
        }
        Some((used_slots(state, c.owner, base), slots))
    })
}

fn used_slots(state: &GameState, owner: PlayerId, base: Base) -> i32 {
    // An improvement's component ID includes both builder and plot. A
    // replacement strip can coexist with a former owner's detached flights.
    state
        .flights()
        .iter()
        .filter(|f| f.base == base && state.units().get(f.unit).is_some_and(|u| u.owner == owner))
        .count() as i32
}

/// Deployed aircraft retain a slot even when another player can see
/// their patrol and the carrier is out of sight.
pub fn carrier_capacity(state: &GameState, actor: PlayerId, carrier: UnitId) -> Option<(i32, i32)> {
    let base = Base::Carrier(carrier);
    let (_, slots) = base_capacity(state, actor, base, None)?;
    Some((used_slots(state, actor, base), slots))
}

fn base_slot(
    state: &GameState,
    actor: PlayerId,
    base: Base,
    returning: Option<UnitId>,
) -> Option<PlotId> {
    let (plot, slots) = base_capacity(state, actor, base, returning)?;
    let reserved = returning
        .and_then(|id| state.flight(id))
        .is_some_and(|f| f.base == base);
    (slots > 0 && (reserved || used_slots(state, actor, base) < slots)).then_some(plot)
}

// AdjustDistrictAirSlots applies on the building's own district. The
// retirement grant is attached independently of the buildings.
pub(crate) fn district_slots(
    s: &GameState,
    d: &crate::state::District,
    c: &crate::state::City,
) -> i32 {
    let r = s.rules();
    let def = r.district(d.kind);
    let mut slots = i32::from(def.air_slots);
    if def.role == DistrictRole::Aerodrome {
        slots += d.repair_air_slots + i32::from(s.great_people().extra_air_slot == Some(d.id));
        for i in c.buildings.iter_ones() {
            let b = &r.buildings[i];
            // Permanent grants survive building damage. Training and
            // airlift still depend on an operating building.
            if b.air_slots > 0
                && b.district == d.kind
                && c.building_plot(b.kind).is_none_or(|p| p == d.plot)
            {
                slots += i32::from(b.air_slots);
            }
        }
    }
    slots
}

fn base_capacity(
    state: &GameState,
    actor: PlayerId,
    base: Base,
    returning: Option<UnitId>,
) -> Option<(PlotId, i32)> {
    let rules = state.rules();
    let (plot, slots) = match base {
        Base::Center(id) => {
            let c = state.cities().get(id).filter(|c| c.owner == actor)?;
            let d = state.districts().get(state.board().district(c.plot)?)?;
            if d.pillaged {
                return None;
            }
            (c.plot, district_slots(state, d, c))
        }
        Base::Aerodrome(id) => {
            let d = state.districts().get(id).filter(|d| {
                d.completed && !d.pillaged && rules.district(d.kind).role == DistrictRole::Aerodrome
            })?;
            let c = state.cities().get(d.city).filter(|c| c.owner == actor)?;
            (d.plot, district_slots(state, d, c))
        }
        Base::Airstrip(plot) => {
            let b = state.board();
            if plot.index() >= b.plot_count()
                || b.improvement_owner(plot) != Some(actor)
                || returning.is_none() && b.is_improvement_pillaged(plot)
            {
                return None;
            }
            let slots = rules.improvement(b.improvement(plot)?).air_slots;
            (plot, i32::from(slots))
        }
        Base::Carrier(id) => {
            let u = state.units().get(id).filter(|u| u.owner == actor)?;
            let def = rules.unit(u.kind);
            if def.air_slots == 0 {
                return None;
            }
            (
                u.plot,
                i32::from(def.air_slots) + modifiers::unit_bonus(state, u, Channel::AirSlots),
            )
        }
    };
    Some((plot, slots))
}

pub fn can_train_aircraft(state: &GameState, city: CityId) -> bool {
    aerodrome_capacity(state, city).is_some_and(|(used, slots)| used < slots)
}

pub fn production_base(state: &GameState, city: CityId) -> Option<(Base, PlotId)> {
    let c = state.cities().get(city)?;
    // CanTrain checks available slots. CreateUnit itself uses a positive
    // slot count, even for a grant when every slot already has a child.
    // Stackable aircraft never spill to the center due to occupancy.
    for &id in &c.districts {
        let base = Base::Aerodrome(id);
        if let Some((plot, slots)) = base_capacity(state, c.owner, base, None)
            && slots > 0
            && state.fallout(plot) == 0
            && !fields::occupied(state, c.owner, plot)
        {
            return Some((base, plot));
        }
    }
    let d = state.districts().get(state.board().district(c.plot)?)?;
    (d.completed && district_slots(state, d, c) > 0).then_some((Base::Center(city), c.plot))
}

/// MoveChildren leaves a patrol in place while the carrier is within
/// deployment range. A forced return finishes the aircraft's moves.
pub(crate) fn carrier_moved(w: &mut WorldMut<'_>, carrier: UnitId, destination: PlotId) {
    // A recalled patrol can arrive before a resting sibling. Take the
    // snapshot before a docked return can change the parent.
    let children: Vec<_> = w
        .state()
        .flights()
        .iter()
        .copied()
        .filter(|f| f.base == Base::Carrier(carrier))
        .collect();
    for f in children {
        let Some(plot) = f.patrol else {
            let from = w.state().units().get(f.unit).unwrap().plot;
            w.move_one(f.unit, destination);
            arrival(w, f.unit, from);
            continue;
        };
        let s = w.state();
        let u = s.units().get(f.unit).unwrap();
        let range = crate::movement::allowance(s, u, plot, false).q8() / 256;
        if s.board().geometry().distance(plot, destination) > range
            && let Some(placement) = landing(s, u, destination)
        {
            apply(w, placement);
        }
    }
}

pub fn patrol_targets<'a>(
    state: &'a GameState,
    actor: PlayerId,
    unit: UnitId,
) -> impl Iterator<Item = PlotId> + 'a {
    let rules = state.rules();
    state
        .units()
        .get(unit)
        .into_iter()
        .filter(move |u| u.owner == actor && rules.unit(u.kind).class == UnitClass::AirFighter)
        .flat_map(move |u| {
            let range = crate::movement::allowance(state, u, u.plot, false).q8() / 256;
            state
                .board()
                .geometry()
                .neighborhood(u.plot, range as u16)
                .filter_map(move |plot| {
                    prepare(state, actor, Order::Patrol { unit, plot }, true)
                        .ok()
                        .map(|_| plot)
                })
        })
}

pub(crate) fn prepare(
    state: &GameState,
    actor: PlayerId,
    order: Order,
    observed: bool,
) -> Result<Option<Placement>, &'static str> {
    let rules = state.rules();
    let id = match order {
        Order::Rebase { unit, .. } | Order::Patrol { unit, .. } | Order::Return { unit } => unit,
    };
    let u = state
        .units()
        .get(id)
        .filter(|u| u.owner == actor)
        .ok_or("unavailable aircraft")?;
    let def = rules.unit(u.kind);
    if def.domain != Domain::Air || (u.movement.is_zero() && !matches!(order, Order::Patrol { .. }))
    {
        return Err("aircraft unavailable");
    }
    let current = u.plot;
    let moves = crate::movement::allowance(state, u, current, false).q8() / 256;
    // ChangeOwner creates the aircraft without its predecessor's pairing.
    // ReBase only requires movement and a legal receiving base.
    let flight = state.flight(id);
    if flight.is_none() && !matches!(order, Order::Rebase { .. }) {
        return Err("aircraft has no base");
    }
    let rebase = |base| {
        // Orders ultimately target a location. Keep the requested identity
        // private to its owner, then consider every receiver at that plot.
        let (destination, _) = base_capacity(state, actor, base, Some(id)).ok_or("invalid base")?;
        let patrolling = flight.is_some_and(|f| f.patrol.is_some());
        if receiver(state, u, destination, Some(observed), patrolling).is_none() {
            return Err("no available slot");
        }
        if destination == current && flight.is_none_or(|f| f.patrol.is_none()) {
            return Err("already at base");
        }
        if state.board().geometry().distance(current, destination) > 2 * moves {
            return Err("out of range");
        }
        Ok(destination)
    };
    let destination = match order {
        Order::Rebase { base, .. } => rebase(base)?,
        Order::Patrol { plot, .. } => {
            if def.class != UnitClass::AirFighter || plot.index() >= state.board().plot_count() {
                return Err("invalid patrol");
            }
            let home = flight
                .and_then(|f| f.base.plot(state))
                .ok_or("aircraft has no base")?;
            let board = state.board();
            if !state
                .players()
                .get(actor)
                .unwrap()
                .visible
                .contains(plot.index())
                || board.landmark(plot).is_some_and(|l| l.teleport)
                || !(board.is_passable_land(plot) || board.is_navigable_water(plot))
                || board.geometry().distance(current, plot) > moves
                || board.geometry().distance(home, plot) > moves
                || board
                    .owner(plot)
                    .is_some_and(|p| p != actor && !state.diplomacy().get(actor, p).alliance)
                || state.units().iter().any(|(other, v)| {
                    other != id
                        && rules.unit(v.kind).layer_mask() == def.layer_mask()
                        && (v.owner != actor || rules.unit(v.kind).formation == def.formation)
                        && v.plot == plot
                        && (!observed
                            || v.owner == actor
                            || crate::visibility::sees_unit(
                                state,
                                state.players().get(actor).unwrap(),
                                v,
                            ))
                })
            {
                return Err("invalid deployment site");
            }
            // Manager::Start sets HOLD at zero moves but still calls Deploy::Start.
            // It sets INTERCEPT before MoveTo and deletes the node immediately.
            // A spent formation cannot pay even the minimum step cost. Validate
            // the requested site above, then patrol in place without retrying.
            if u.movement.is_zero() { current } else { plot }
        }
        Order::Return { .. } => {
            let flight = flight.ok_or("aircraft has no base")?;
            flight.patrol.ok_or("not on patrol")?;
            rebase(flight.base)?
        }
    };
    Ok(if matches!(order, Order::Patrol { .. }) {
        Some(Placement {
            unit: id,
            base: flight.unwrap().base,
            plot: destination,
            patrol: true,
        })
    } else {
        landing(state, u, destination)
    })
}

// ReBaseUnit tries the district, then carriers in plot arrival order,
// then the improvement. Only explicit operation checks test occupation.
pub fn rebase_at(s: &GameState, unit: UnitId, plot: PlotId) -> Option<Order> {
    let u = s.units().get(unit)?;
    let patrolling = s.flight(unit).is_some_and(|f| f.patrol.is_some());
    let base = receiver(s, u, plot, Some(true), patrolling)?;
    Some(Order::Rebase { unit, base })
}

pub fn closer_base(s: &GameState, actor: PlayerId, unit: UnitId, goal: PlotId) -> Option<Order> {
    let u = s.units().get(unit).filter(|u| u.owner == actor)?;
    let g = s.board().geometry();
    let current = g.distance(u.plot, goal);
    s.players()
        .get(actor)?
        .discovered
        .iter_ones()
        .map(|i| PlotId::new(i as u32))
        .filter(|&p| g.distance(p, goal) < current)
        .filter_map(|p| {
            let base = receiver(s, u, p, Some(true), false)?;
            let order = Order::Rebase { unit, base };
            forecast_order(s, actor, order)?;
            Some((g.distance(p, goal), order))
        })
        .min_by_key(|x| x.0)
        .map(|x| x.1)
}

fn receiver(
    state: &GameState,
    u: &Unit,
    plot: PlotId,
    explicit: Option<bool>,
    allow_return: bool,
) -> Option<Base> {
    let rules = state.rules();
    let can_receive = |base| {
        if !allow_return && state.flight(u.id).is_some_and(|f| f.base == base) {
            return false;
        }
        // CanStart accepts a patrol even if this receiver is full.
        // ReBaseUnit still needs a vacant slot or the aircraft's own slot.
        let accepts = if explicit.is_some() && allow_return {
            base_capacity(state, u.owner, base, Some(u.id)).is_some()
        } else {
            base_slot(state, u.owner, base, Some(u.id)).is_some()
        };
        accepts
            && explicit.is_none_or(|observed| {
                !fields::blocked_destination(state, u.owner, base, plot, observed)
            })
    };
    if let Some(d) = state
        .board()
        .district(plot)
        .and_then(|id| state.districts().get(id))
        && let Some(base) = fields::district_base(rules, d)
        && can_receive(base)
    {
        return Some(base);
    }
    if let Some((id, _)) = state
        .units()
        .iter()
        .filter(|(id, ship)| {
            ship.plot == plot
                && ship.owner == u.owner
                && rules.unit(ship.kind).air_slots > 0
                && can_receive(Base::Carrier(*id))
        })
        .min_by_key(|(id, _)| state.arrival_order(*id))
    {
        return Some(Base::Carrier(id));
    }
    let strip = Base::Airstrip(plot);
    can_receive(strip).then_some(strip)
}

// Placement::Set runs improvement entry and fortification even for a
// deployed fighter. A change in activity alone is not a fresh arrival.
fn arrival(w: &mut WorldMut<'_>, id: UnitId, from: PlotId) {
    let plot = w.state().units().get(id).unwrap().plot;
    if from == plot {
        return;
    }
    crate::movement::placement::finish_placement(w, id);
}

pub(crate) fn apply(world: &mut WorldMut<'_>, placement: Placement) {
    let Placement {
        unit,
        base,
        plot,
        patrol,
    } = placement;
    let from = world.state().units().get(unit).unwrap().plot;
    if patrol {
        world.patrol(unit, Some(plot));
    } else {
        world.move_unit(unit, plot);
        world.base_aircraft(unit, base);
    }
    arrival(world, unit, from);
    // Only Formation::ChangeMovesRemaining resamples healing. FinishMoves
    // alone leaves the existing flag intact when MoveTo did not place a unit.
    let u = world.state().units().get(unit).unwrap();
    let eligible = if from == plot {
        u.eligible_to_heal
    } else {
        crate::engine::healing::after_action(world.state(), u)
    };
    // Deploy and ReBaseUnit finish movement without spending an attack.
    world.finish_unit_air_action(unit, eligible);
}

mod projection;
pub(super) use projection::Projection;
pub use projection::{DefenseForecast, project_defense, project_strike};
mod defense;
pub use defense::Defense;
pub(crate) use defense::combat_base;
pub(super) use defense::{
    anti_air_strength, choose_defense, pillage, select, support_bonus, target,
};
mod strike;
pub(super) use strike::{Exchange, simulate, support_exchange};
pub use strike::{Forecast, forecast};

pub(super) fn required_hp(state: &GameState, unit: &Unit) -> i32 {
    let rules = state.rules();
    if rules.unit(unit.kind).flags.advanced_pillaging
        || modifiers::has_ability(state, unit, c6_rules::RuleFlag::AdvancedPillaging)
    {
        1
    } else {
        50
    }
}

mod fields;
pub use fields::rebase_targets;
pub(crate) use fields::{
    annexed, blocked_destination, evacuate_city, evacuate_razed_city, expel, opening,
};
