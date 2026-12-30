//! Basing, fighter patrols and air defense shared by previews and attacks.
use crate::WorldMut;
use crate::modifiers;
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, DistrictRole, Domain, UnitClass};
use crate::state::{GameState, StandingOrder, Unit, air::Base};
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

/// Physical destination and reserved slot after a successful order.
/// Rebase operations specify a plot through the requested base. A
/// co-located district can take precedence over the named carrier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub base: Base,
    pub plot: PlotId,
    pub patrol: bool,
}

impl Plan {
    fn placement(&self, r: &CompiledRules, s: &GameState) -> Placement {
        let (base, patrol) = match self.order {
            Order::Patrol { unit, .. } => (s.flight(unit).unwrap().base, true),
            Order::Rebase { unit, .. } | Order::Return { unit } => {
                let u = s.units().get(unit).unwrap();
                (
                    receiver(r, s, u, self.destination, None, true)
                        .expect("validated rebase destination"),
                    false,
                )
            }
        };
        Placement {
            base,
            plot: self.destination,
            patrol,
        }
    }
}

pub fn forecast_order(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    order: Order,
) -> Option<Placement> {
    Some(plan(r, s, actor, order, true).ok()?.placement(r, s))
}

pub fn available_base(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    base: Base,
) -> Option<PlotId> {
    let plot = base_slot(rules, state, actor, base, None)?;
    if !matches!(base, Base::Carrier(_)) && fields::occupied(rules, state, actor, plot) {
        return None;
    }
    Some(plot)
}

/// Occupied and total air slots at the city's operational Aerodrome.
/// New production cannot use the separate city center base.
pub fn aerodrome_capacity(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
) -> Option<(i32, i32)> {
    capacity(rules, state, city, false)
}

pub fn observed_aerodrome_capacity(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
) -> Option<(i32, i32)> {
    capacity(rules, state, city, true)
}

fn capacity(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    observed: bool,
) -> Option<(i32, i32)> {
    let c = state.cities().get(city)?;
    c.districts.iter().find_map(|&id| {
        let base = Base::Aerodrome(id);
        let (plot, slots) = base_capacity(rules, state, c.owner, base, None)?;
        if state.fallout(plot) > 0
            || fields::check_occupation(rules, state, c.owner, plot, observed)
        {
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
pub fn carrier_capacity(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    carrier: UnitId,
) -> Option<(i32, i32)> {
    let base = Base::Carrier(carrier);
    let (_, slots) = base_capacity(rules, state, actor, base, None)?;
    Some((used_slots(state, actor, base), slots))
}

fn base_slot(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    base: Base,
    returning: Option<UnitId>,
) -> Option<PlotId> {
    let (plot, slots) = base_capacity(rules, state, actor, base, returning)?;
    let reserved = returning
        .and_then(|id| state.flight(id))
        .is_some_and(|f| f.base == base);
    (slots > 0 && (reserved || used_slots(state, actor, base) < slots)).then_some(plot)
}

// AdjustDistrictAirSlots applies on the building's own district. The
// retirement grant is attached independently of the buildings.
pub(crate) fn district_slots(
    r: &CompiledRules,
    s: &GameState,
    d: &crate::state::District,
    c: &crate::state::City,
) -> i32 {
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
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    base: Base,
    returning: Option<UnitId>,
) -> Option<(PlotId, i32)> {
    let (plot, slots) = match base {
        Base::Center(id) => {
            let c = state.cities().get(id).filter(|c| c.owner == actor)?;
            let d = state.districts().get(state.board().district(c.plot)?)?;
            if d.pillaged {
                return None;
            }
            (c.plot, district_slots(rules, state, d, c))
        }
        Base::Aerodrome(id) => {
            let d = state.districts().get(id).filter(|d| {
                d.completed && !d.pillaged && rules.district(d.kind).role == DistrictRole::Aerodrome
            })?;
            let c = state.cities().get(d.city).filter(|c| c.owner == actor)?;
            (d.plot, district_slots(rules, state, d, c))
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
                i32::from(def.air_slots)
                    + modifiers::unit_bonus(rules, state, u, Channel::AirSlots),
            )
        }
    };
    Some((plot, slots))
}

pub fn can_train_aircraft(rules: &CompiledRules, state: &GameState, city: CityId) -> bool {
    aerodrome_capacity(rules, state, city).is_some_and(|(used, slots)| used < slots)
}

pub fn production_base(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
) -> Option<(Base, PlotId)> {
    let c = state.cities().get(city)?;
    // CanTrain checks available slots. CreateUnit itself uses a positive
    // slot count, even for a grant when every slot already has a child.
    // Stackable aircraft never spill to the center due to occupancy.
    for &id in &c.districts {
        let base = Base::Aerodrome(id);
        if let Some((plot, slots)) = base_capacity(rules, state, c.owner, base, None)
            && slots > 0
            && state.fallout(plot) == 0
            && !fields::occupied(rules, state, c.owner, plot)
        {
            return Some((base, plot));
        }
    }
    let d = state.districts().get(state.board().district(c.plot)?)?;
    (d.completed && district_slots(rules, state, d, c) > 0).then_some((Base::Center(city), c.plot))
}

/// The spatial index and unit location include deployed patrols.
pub fn position(_rules: &CompiledRules, _state: &GameState, u: &Unit) -> PlotId {
    u.plot
}

/// MoveChildren leaves a patrol in place while the carrier is within
/// deployment range. A forced return finishes the aircraft's moves.
pub(crate) fn carrier_moved(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    carrier: UnitId,
    destination: PlotId,
) {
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
            arrival(r, w, f.unit, from);
            continue;
        };
        let s = w.state();
        let u = s.units().get(f.unit).unwrap();
        let range = crate::movement::allowance(r, s, u, plot, false).q8() / 256;
        if s.board().geometry().distance(plot, destination) > range {
            apply(
                r,
                w,
                Plan {
                    order: Order::Return { unit: f.unit },
                    destination,
                },
            );
        }
    }
}

pub fn patrol_targets<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    actor: PlayerId,
    unit: UnitId,
) -> impl Iterator<Item = PlotId> + 'a {
    state
        .units()
        .get(unit)
        .into_iter()
        .filter(move |u| u.owner == actor && rules.unit(u.kind).class == UnitClass::AirFighter)
        .flat_map(move |u| {
            let range = crate::movement::allowance(rules, state, u, u.plot, false).q8() / 256;
            state
                .board()
                .geometry()
                .neighborhood(u.plot, range as u16)
                .filter_map(move |plot| {
                    plan(rules, state, actor, Order::Patrol { unit, plot }, true)
                        .ok()
                        .map(|_| plot)
                })
        })
}

pub fn prepare(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<Plan, &'static str> {
    plan(rules, state, actor, order, false)
}

fn plan(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    order: Order,
    observed: bool,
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
    if def.domain != Domain::Air || (u.movement.is_zero() && !matches!(order, Order::Patrol { .. }))
    {
        return Err("aircraft unavailable");
    }
    let current = position(rules, state, u);
    let moves = crate::movement::allowance(rules, state, u, current, false).q8() / 256;
    // ChangeOwner creates the aircraft without its predecessor's pairing.
    // ReBase only requires movement and a legal receiving base.
    let flight = state.flight(id);
    if flight.is_none() && !matches!(order, Order::Rebase { .. }) {
        return Err("aircraft has no base");
    }
    let rebase = |base| {
        // Orders ultimately target a location. Keep the requested identity
        // private to its owner, then consider every receiver at that plot.
        let (destination, _) =
            base_capacity(rules, state, actor, base, Some(id)).ok_or("invalid base")?;
        let patrolling = flight.is_some_and(|f| f.patrol.is_some());
        if receiver(rules, state, u, destination, Some(observed), patrolling).is_none() {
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
                        && position(rules, state, v) == plot
                        && (!observed
                            || v.owner == actor
                            || crate::visibility::sees_unit(
                                rules,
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
    Ok(Plan { order, destination })
}

// ReBaseUnit tries the district, then carriers in plot arrival order,
// then the improvement. Only explicit operation checks test occupation.
fn receiver(
    rules: &CompiledRules,
    state: &GameState,
    u: &Unit,
    plot: PlotId,
    explicit: Option<bool>,
    allow_return: bool,
) -> Option<Base> {
    let can_receive = |base| {
        if !allow_return && state.flight(u.id).is_some_and(|f| f.base == base) {
            return false;
        }
        base_slot(rules, state, u.owner, base, Some(u.id)).is_some()
            && explicit.is_none_or(|observed| {
                !fields::blocked_destination(rules, state, u.owner, base, plot, observed)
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
fn arrival(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, from: PlotId) {
    let plot = w.state().units().get(id).unwrap().plot;
    if from == plot {
        return;
    }
    crate::movement::placement::finish_placement(r, w, id);
}

pub(crate) fn apply(rules: &CompiledRules, world: &mut WorldMut<'_>, plan: Plan) {
    let (unit, from) = match plan.order {
        Order::Rebase { unit, .. } | Order::Return { unit } => {
            let s = world.state();
            let u = s.units().get(unit).unwrap();
            let base = plan.placement(rules, s).base;
            let from = u.plot;
            world.move_unit(unit, plan.destination);
            world.base_aircraft(unit, base);
            (unit, from)
        }
        Order::Patrol { unit, .. } => {
            let from = world.state().units().get(unit).unwrap().plot;
            world.patrol(unit, Some(plan.destination));
            (unit, from)
        }
    };
    arrival(rules, world, unit, from);
    // Only Formation::ChangeMovesRemaining resamples healing. FinishMoves
    // alone leaves the existing flag intact when MoveTo did not place a unit.
    let u = world.state().units().get(unit).unwrap();
    let eligible = if from == plan.destination {
        u.eligible_to_heal
    } else {
        crate::engine::healing::after_action(rules, world.state(), u)
    };
    world.edit_unit(unit, |u| {
        u.eligible_to_heal = eligible;
        u.acted_this_turn = true;
        u.movement = MovementPoints::ZERO;
        // Deploy and ReBaseUnit finish movement without spending an attack.
        u.has_moved = true;
        u.standing_order = StandingOrder::None;
    });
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

pub(super) fn required_hp(rules: &CompiledRules, state: &GameState, unit: &Unit) -> i32 {
    if rules.unit(unit.kind).flags.advanced_pillaging
        || modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::AdvancedPillaging)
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
