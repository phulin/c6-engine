//! Unified movement domain: step cost rules, Zone of Control, embarkation,
//! and single-step execution. All unit capabilities come from `UnitDef.flags`.

pub(crate) mod borders;
mod frontier;
mod jump;
pub use jump::prepare_jump;
pub mod infrastructure;
pub(crate) mod navigation;
pub(crate) mod placement;
mod profile;
mod queue;
pub mod search;
mod tactics;
pub mod transfer;
pub(crate) mod villages;
pub(crate) mod zoc;
pub use navigation::NavView;
pub use tactics::{SpatialQueries, SpatialScratch};

use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, Domain, FormationClass, TargetKind};
use c6_state::{GameState, StandingOrder, WorldMut};

pub use search::{Arrival, find_path, reachable_plots, route, tactical_reach};

/// Maximum movement allowance for `unit_id` at the start of a turn.
#[inline]
pub fn max_movement(rules: &CompiledRules, state: &GameState, unit_id: UnitId) -> MovementPoints {
    let Some(u) = state.units().get(unit_id) else {
        return MovementPoints::ZERO;
    };
    formation_allowance(rules, state, u, u.embarked)
}

fn formation_allowance(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    embarked: bool,
) -> MovementPoints {
    let water = if naval_lead(rules, u) {
        !profile::TileNav::live(rules, state, u.plot).land()
    } else {
        embarked
    };
    formation_moves(rules, state, u, water)
}

fn naval_lead(r: &CompiledRules, u: &c6_state::Unit) -> bool {
    u.escort.is_some() && r.unit(u.kind).domain == Domain::Sea
}
fn shares_mobility(r: &CompiledRules, s: &GameState, u: &c6_state::Unit) -> bool {
    modifiers::has_ability(r, s, u, c6_rules::RuleFlag::EscortMobility)
}
/// Apply the same surface to each member. A ship remains a naval unit
/// while its land partner embarks or disembarks at the shore.
fn formation_moves(
    r: &CompiledRules,
    s: &GameState,
    u: &c6_state::Unit,
    water: bool,
) -> MovementPoints {
    let moves = |v: &c6_state::Unit| {
        allowance(
            r,
            s,
            v,
            u.plot,
            water && r.unit(v.kind).domain == Domain::Land,
        )
    };
    let own = moves(u);
    let Some(partner) = u.escort.and_then(|id| s.units().get(id)) else {
        return own;
    };
    let other = moves(partner);
    let mut limit = own.min(other);
    if shares_mobility(r, s, u) {
        limit = own;
    }
    if shares_mobility(r, s, partner) {
        limit = limit.max(other);
    }
    limit
}

pub fn can_escort(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    guard: UnitId,
    charge: UnitId,
) -> bool {
    let (Some(a), Some(b)) = (state.units().get(guard), state.units().get(charge)) else {
        return false;
    };
    a.owner == actor
        && b.owner == actor
        && a.plot == b.plot
        && a.escort.is_none()
        && b.escort.is_none()
        && rules.unit(b.kind).on_primary_layer()
        && match (rules.unit(a.kind).formation, rules.unit(b.kind).formation) {
            (
                FormationClass::Naval,
                FormationClass::LandCombat | FormationClass::Civilian | FormationClass::Support,
            ) => true,
            (FormationClass::LandCombat, FormationClass::Civilian | FormationClass::Support) => {
                a.embarked == b.embarked
            }
            _ => false,
        }
}

fn embarked_base(r: &CompiledRules, s: &GameState, owner: PlayerId) -> u32 {
    let bonus = modifiers::sum_i32(
        r,
        s,
        TargetKind::Player,
        Channel::EmbarkedMovement,
        &EvalContext::for_player(owner),
    );
    2 + bonus.max(0) as u32
        + s.players()
            .get(owner)
            .map_or(0, |p| (p.techs.0 & r.embark_speed_techs.0).count_ones())
}

pub(crate) fn allowance(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    plot: PlotId,
    embarked: bool,
) -> MovementPoints {
    let unit_id = u.id;
    let def = rules.unit(u.kind);
    let base = if embarked {
        embarked_base(rules, state, u.owner)
    } else {
        def.base_movement as u32
    };
    let ctx = EvalContext::for_unit(u.owner, unit_id, plot);
    let bonus = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Unit,
        Channel::MovementAllowance,
        &ctx,
    );
    let commander = crate::progression::great_people::military::commanded(rules, state, u, plot);
    MovementPoints::from_whole(base).add_signed_whole(
        bonus + i32::from(commander) + state.unit_grants(unit_id).training.movement(),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepCost {
    pub cost: MovementPoints,
    pub triggers_zoc: bool,
    pub next_embarked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveError {
    UnknownUnit,
    NotOwned,
    NotAdjacent,
    InvalidSwap,
    InvalidTransfer,
    InvalidEscort,
    NoMovement,
    Impassable,
    ClosedBorders,
    BlockedByFriendlyStack,
    BlockedByEnemy,
    CliffBlocked,
    CannotEmbark,
    CannotEnterOcean,
    InsufficientMovement,
}

/// Checks if `owner` can enter territory owned by `plot_owner`.
#[inline]
pub fn can_enter_territory(
    state: &GameState,
    actor: PlayerId,
    plot_owner: Option<PlayerId>,
) -> bool {
    borders::can_enter(c6_rules::stock_rules().0, state, actor, plot_owner)
}

/// Checks whether `dest` is in enemy Zone of Control for `unit_id`.
pub fn is_in_enemy_zoc(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    dest: PlotId,
    next_embarked: bool,
) -> bool {
    let Some(u) = state.units().get(unit_id) else {
        return false;
    };
    let def = rules.unit(u.kind);
    if def.flags.ignores_zoc {
        return false;
    }
    let domain = if next_embarked {
        Domain::Sea
    } else {
        def.domain
    };
    zoc::at(rules, state, runtime, u, domain, dest)
}

/// Evaluates whether `unit_id` can take a single directed step `from -> to`
/// (ignoring current remaining MP; callers check `can_enter` or multi-turn budget).
pub fn evaluate_step(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    from: PlotId,
    to: PlotId,
    embarked: bool,
    allow_pass_through_friendly: bool,
) -> Result<StepCost, MoveError> {
    let unit = state.units().get(unit_id).ok_or(MoveError::UnknownUnit)?;
    use profile::{Edge, Member, Occupants, TileNav};
    let b = state.board();
    let dir = b
        .geometry()
        .direction_between(from, to)
        .ok_or(MoveError::NotAdjacent)?;
    let mut occupants = Occupants::default();
    for id in runtime.units_at(to) {
        if id != unit_id
            && let Some(other) = state.units().get(id)
        {
            occupants.add(
                rules.unit(other.kind),
                other.owner == unit.owner,
                state.is_at_war(unit.owner, other.owner),
            );
        }
    }
    let edge = Edge {
        from: TileNav::live(rules, state, from),
        to: TileNav::live(rules, state, to),
        dir: dir as usize,
        owner: b.owner(to),
        closed: !borders::can_enter(rules, state, unit.owner, b.owner(to)),
        guarded: zoc::Site::live(rules, state, to)
            .guarded(unit.owner, |host| state.is_at_war(unit.owner, host)),
        occupants,
    };
    let member = |u: &c6_state::Unit| {
        let profile = Member::resolve(rules, state, u)?;
        let start = if u.id == unit_id {
            embarked
        } else {
            profile.embarked_at(edge.from)
        };
        let mut step = profile.step(edge, start, allow_pass_through_friendly)?;
        step.triggers_zoc = is_in_enemy_zoc(rules, state, runtime, u.id, to, step.next_embarked);
        Ok::<_, MoveError>(step)
    };
    let mut step = member(unit)?;
    if let Some(id) = unit.escort {
        let partner = member(state.units().get(id).ok_or(MoveError::InvalidEscort)?)?;
        step.cost = step.cost.max(partner.cost);
        step.triggers_zoc |= partner.triggers_zoc;
    }
    Ok(step)
}

#[derive(Clone, Copy, Debug)]
pub struct StepPlan {
    pub exit_cost: MovementPoints,
    pub unit: UnitId,
    pub from: PlotId,
    pub to: PlotId,
    pub cost: MovementPoints,
    pub triggers_zoc: bool,
    pub next_embarked: bool,
}

/// Crossing to a slower domain leaves a one-step exit charge. Admission
/// still uses the cost of entering the tile before that charge applies.
fn transition_exit(
    rules: &CompiledRules,
    state: &GameState,
    unit: &c6_state::Unit,
    to: PlotId,
    step: StepCost,
    available: MovementPoints,
) -> MovementPoints {
    let (from_water, to_water) = if naval_lead(rules, unit) {
        (
            !profile::TileNav::live(rules, state, unit.plot).land(),
            !profile::TileNav::live(rules, state, to).land(),
        )
    } else {
        (unit.embarked, step.next_embarked)
    };
    if to_water != from_water && !step.triggers_zoc && step.cost < available {
        available - formation_moves(rules, state, unit, to_water)
    } else {
        MovementPoints::ZERO
    }
}

pub fn prepare_step(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    unit_id: UnitId,
    to: PlotId,
) -> Result<StepPlan, MoveError> {
    prepare_directed_step(rules, state, runtime, actor, unit_id, to, false)
}

/// Both halves must be legal before the first unit moves.
pub fn prepare_swap(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    first: UnitId,
    second: UnitId,
) -> Result<[StepPlan; 2], MoveError> {
    let a = state.units().get(first).ok_or(MoveError::UnknownUnit)?;
    let b = state.units().get(second).ok_or(MoveError::UnknownUnit)?;
    if a.owner != actor || b.owner != actor {
        return Err(MoveError::NotOwned);
    }
    if a.escort.is_some() || b.escort.is_some() {
        return Err(MoveError::InvalidEscort);
    }
    if a.plot == b.plot || rules.unit(a.kind).stack_bit() != rules.unit(b.kind).stack_bit() {
        return Err(MoveError::InvalidSwap);
    }
    for (id, u) in [(first, a), (second, b)] {
        if has_friendly_formation_conflict(
            rules,
            state,
            runtime,
            actor,
            rules.unit(u.kind),
            u.plot,
            Some(id),
        ) {
            return Err(MoveError::BlockedByFriendlyStack);
        }
    }
    Ok([
        prepare_directed_step(rules, state, runtime, actor, first, b.plot, true)?,
        prepare_directed_step(rules, state, runtime, actor, second, a.plot, true)?,
    ])
}

fn prepare_directed_step(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    unit_id: UnitId,
    to: PlotId,
    swapping: bool,
) -> Result<StepPlan, MoveError> {
    let unit = state.units().get(unit_id).ok_or(MoveError::UnknownUnit)?;
    if unit.owner != actor {
        return Err(MoveError::NotOwned);
    }
    let cursor = formation_cursor(rules, state, *unit)?;
    prepare_from(rules, state, runtime, &cursor, to, swapping)
}

/// Movement orders use the group's budget. Unit actions and detaching use
/// the individual budgets, even if a member has already reached zero.
pub(crate) fn formation_cursor(
    rules: &CompiledRules,
    state: &GameState,
    mut unit: c6_state::Unit,
) -> Result<c6_state::Unit, MoveError> {
    if let Some(id) = unit.escort {
        let other = state.units().get(id).ok_or(MoveError::InvalidEscort)?;
        if other.escort != Some(unit.id) || other.plot != unit.plot {
            return Err(MoveError::InvalidEscort);
        }
        unit.has_moved |= other.has_moved
            || other.movement != other.movement_start
            || unit.movement != unit.movement_start;
        let shares = [
            shares_mobility(rules, state, &unit),
            shares_mobility(rules, state, other),
        ];
        let budget = |a: MovementPoints, b: MovementPoints| match shares {
            [false, false] => a.min(b),
            [true, false] => a,
            [false, true] => b,
            [true, true] => a.max(b),
        };
        unit.movement = budget(unit.movement, other.movement);
        unit.movement_start = budget(unit.movement_start, other.movement_start);
        unit.exit_cost = unit.exit_cost.max(other.exit_cost);
    }
    Ok(unit)
}

pub(crate) fn prepare_from(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit: &c6_state::Unit,
    to: PlotId,
    pass: bool,
) -> Result<StepPlan, MoveError> {
    let unit_id = unit.id;
    if unit.movement.is_zero() {
        return Err(MoveError::NoMovement);
    }
    let mut step = evaluate_step(
        rules,
        state,
        runtime,
        unit_id,
        unit.plot,
        to,
        unit.embarked,
        pass,
    )?;
    step.cost = step.cost + unit.exit_cost;
    let exit_cost = transition_exit(rules, state, unit, to, step, unit.movement);
    // Civ VI minimum 1-tile move rule: unmoved unit with full starting MP can enter any adjacent passable tile.
    let allowance = if !unit.has_moved {
        unit.movement_start
    } else {
        MovementPoints::MAX
    };
    if !unit.movement.can_enter(step.cost, allowance) {
        return Err(MoveError::InsufficientMovement);
    }
    Ok(StepPlan {
        exit_cost,
        unit: unit_id,
        from: unit.plot,
        to,
        cost: step.cost,
        triggers_zoc: step.triggers_zoc,
        next_embarked: step.next_embarked,
    })
}

/// Result of applying a single validated movement step.
#[derive(Clone, Debug, Default)]
pub struct StepOutcome {
    pub captured_civilians: Vec<UnitId>,
    pub cleared_camp: bool,
    pub claimed_village: bool,
}

pub(crate) fn capture_civilian(world: &mut WorldMut<'_>, captor: UnitId, captive: UnitId) {
    let u = world.state().units().get(captor).expect("validated captor");
    let (owner, tribe) = (u.owner, u.tribe);
    world.transfer_unit(captive, owner);
    world.edit_unit(captive, |u| {
        u.tribe = tribe;
        u.movement = MovementPoints::ZERO;
        u.standing_order = StandingOrder::None;
    });
}

pub fn apply_step(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    plan: StepPlan,
) -> StepOutcome {
    let mover = world
        .state()
        .units()
        .get(plan.unit)
        .expect("validated mover");
    let actor = mover.owner;
    let mut outcome = StepOutcome::default();

    // Other layers can share a plot without occupying it militarily.
    if rules.unit(mover.kind).on_primary_layer() {
        for id in runtime.units_at(plan.to) {
            let Some(other) = world.state().units().get(id) else {
                continue;
            };
            if !world.state().is_at_war(actor, other.owner) {
                continue;
            }
            let def = rules.unit(other.kind);
            if def.flags.capturable_civilian {
                capture_civilian(world, plan.unit, id);
                outcome.captured_civilians.push(id);
            } else if def.domain == Domain::Air {
                // Grounded aircraft cannot hold their base against occupation.
                world.remove_unit(id);
            }
        }
    }
    move_and_spend(rules, world, plan);

    outcome.cleared_camp = crate::world::barbarians::enter_camp(rules, world, plan.to, plan.unit);
    outcome.claimed_village = villages::enter(rules, world, plan.to, plan.unit);
    outcome
}

pub(crate) fn move_and_spend(rules: &CompiledRules, world: &mut WorldMut<'_>, plan: StepPlan) {
    let partner = world.state().units().get(plan.unit).unwrap().escort;
    world.move_formation(plan.unit, plan.to);
    crate::visibility::scout_discoveries(rules, world, plan.unit);
    let arrival = partner.map(|_| profile::TileNav::live(rules, world.state(), plan.to));
    let spend = |u: &mut c6_state::Unit| {
        if plan.triggers_zoc || plan.cost >= u.movement {
            u.movement = MovementPoints::ZERO;
        } else {
            u.movement = u.movement.spend(plan.cost);
        }
        u.has_moved = true;
        u.acted_this_turn = true;
        u.fortified_turns = 0;
        u.embarked = arrival.map_or(plan.next_embarked, |tile| {
            rules.unit(u.kind).domain == Domain::Land && !tile.land()
        });
        u.exit_cost = plan.exit_cost;
    };
    world.edit_unit(plan.unit, spend);
    if let Some(id) = partner {
        world.edit_unit(id, |u| {
            spend(u);
            u.standing_order = StandingOrder::None;
        });
    }
}

/// A formation may be ordered through its civilian member. Both
/// members enter the tile, but its improvement can trigger only once.
pub(crate) fn activating_unit<'a>(
    rules: &CompiledRules,
    state: &'a GameState,
    id: UnitId,
) -> Option<&'a c6_state::Unit> {
    let u = state.units().get(id)?;
    if rules.unit(u.kind).activates_on_entry() {
        return Some(u);
    }
    state.units().get(u.escort?).filter(|v| {
        v.plot == u.plot && v.owner == u.owner && rules.unit(v.kind).activates_on_entry()
    })
}

/// Checks whether a unit can end on `plot` with same-formation friendly stacking check.
#[inline]
pub fn has_friendly_formation_conflict(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    owner: PlayerId,
    def: &c6_rules::UnitDef,
    plot: PlotId,
    ignore_unit: Option<UnitId>,
) -> bool {
    runtime.units_at(plot).any(|uid| {
        Some(uid) != ignore_unit
            && state.units().get(uid).is_some_and(|u| {
                u.owner == owner && rules.unit(u.kind).stack_bit() == def.stack_bit()
            })
    })
}

/// Test the attack edge independently of occupancy. The defender itself
/// would make a normal movement step fail. Embarkation cannot be an attack.
pub(crate) fn melee_approach(
    r: &CompiledRules,
    s: &GameState,
    viewer: &c6_state::Player,
    u: &c6_state::Unit,
    target: PlotId,
) -> bool {
    let Some(dir) = s.board().geometry().direction_between(u.plot, target) else {
        return false;
    };
    let Ok(member) = profile::Member::resolve(r, s, u) else {
        return false;
    };
    member.can_attack(
        navigation::observed_tile(r, s, viewer, u.plot),
        navigation::observed_tile(r, s, viewer, target),
        dir as usize,
        u.embarked,
    )
}
