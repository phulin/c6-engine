//! Unified movement domain: step cost rules, Zone of Control, embarkation,
//! and single-step execution. All unit capabilities come from `UnitDef.flags`.

pub mod infrastructure;
pub(crate) mod navigation;
mod profile;
mod queue;
pub mod search;
mod tactics;
pub use navigation::NavView;
pub use tactics::SpatialQueries;

use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{EntityId, MovementPoints, PlayerId, PlotId, UnitId};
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
    let own = allowance(rules, state, u, u.plot, embarked);
    u.escort
        .and_then(|id| state.units().get(id))
        .map_or(own, |other| {
            own.min(allowance(rules, state, other, u.plot, embarked))
        })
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
        && a.embarked == b.embarked
        && a.escort.is_none()
        && b.escort.is_none()
        && rules.unit(a.kind).formation == FormationClass::LandCombat
        && matches!(
            rules.unit(b.kind).formation,
            FormationClass::Civilian | FormationClass::Support
        )
        && !crate::economy::trade::is_active_trader(state, charge)
}

fn allowance(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    plot: PlotId,
    embarked: bool,
) -> MovementPoints {
    let unit_id = u.id;
    let def = rules.unit(u.kind);
    let base = if embarked {
        2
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
    MovementPoints::from_whole(base).add_signed_whole(bonus)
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
    let Some(owner) = plot_owner else {
        return true;
    };
    owner == actor
        || state.is_at_war(actor, owner)
        || state.diplomacy().has_open_borders(owner, actor)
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
    let Some(unit) = state.units().get(unit_id) else {
        return false;
    };
    let def = rules.unit(unit.kind);
    if def.flags.ignores_zoc {
        return false;
    }
    let board = state.board();
    let geom = board.geometry();
    let actor = unit.owner;

    if infrastructure::improvement_zoc(rules, state, actor, dest, false) {
        return true;
    }
    for n in geom.neighbors_raw(dest) {
        let Some(n) = n.into_option() else { continue };
        if infrastructure::improvement_zoc(rules, state, actor, n, true) {
            return true;
        }
        // Intact enemy defensible district (City Center / Encampment) projects ZoC across rivers.
        if let Some(did) = board.district(n)
            && let Some(dist) = state.districts().get(did)
            && dist.completed
            && !dist.pillaged
            && rules.district(dist.kind).defensible
            && let Some(city) = state.cities().get(dist.city)
            && state.is_at_war(actor, city.owner)
        {
            return true;
        }
        // War-enemy unit with `exerts_zoc`, same domain, unembarked; blocked by river unless in a city.
        if !runtime.has_any_unit(n) {
            continue;
        }
        for other_id in runtime.units_at(n) {
            let Some(other) = state.units().get(other_id) else {
                continue;
            };
            if other.hp <= 0 || other.embarked || !state.is_at_war(actor, other.owner) {
                continue;
            }
            let other_def = rules.unit(other.kind);
            if (!other_def.flags.exerts_zoc
                && !modifiers::has_ability(
                    rules,
                    state,
                    other,
                    c6_rules::RuleFlag::ExertZoneOfControl,
                ))
                || (state.city_at_plot(n).is_none() && board.crosses_river(dest, n))
            {
                continue;
            }
            // Same effective surface domain (embarked land counts as Sea for ZoC).
            let unit_surface = if next_embarked {
                Domain::Sea
            } else {
                def.domain
            };
            if other_def.domain == unit_surface {
                return true;
            }
        }
    }
    false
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
        closed: !can_enter_territory(state, unit.owner, b.owner(to)),
        enemy_city: state
            .city_at_plot(to)
            .is_some_and(|(_, c)| state.is_at_war(unit.owner, c.owner)),
        occupants,
    };
    let member = |u: &c6_state::Unit| {
        let profile = Member::resolve(rules, state, u)?;
        let mut step = profile.step(edge, embarked, allow_pass_through_friendly)?;
        step.triggers_zoc = is_in_enemy_zoc(rules, state, runtime, u.id, to, step.next_embarked);
        Ok::<_, MoveError>(step)
    };
    let mut step = member(unit)?;
    if let Some(id) = unit.escort {
        let partner = member(state.units().get(id).ok_or(MoveError::InvalidEscort)?)?;
        if partner.next_embarked != step.next_embarked {
            return Err(MoveError::InvalidEscort);
        }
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
    embarked: bool,
    step: StepCost,
    available: MovementPoints,
) -> MovementPoints {
    if step.next_embarked != embarked && !step.triggers_zoc && step.cost < available {
        available - formation_allowance(rules, state, unit, step.next_embarked)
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
    if a.plot == b.plot || rules.unit(a.kind).formation != rules.unit(b.kind).formation {
        return Err(MoveError::InvalidSwap);
    }
    for (id, u) in [(first, a), (second, b)] {
        if has_friendly_formation_conflict(
            rules,
            state,
            runtime,
            actor,
            rules.unit(u.kind).formation,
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
    let cursor = formation_cursor(state, *unit)?;
    prepare_from(rules, state, runtime, &cursor, to, swapping)
}

/// The entire formation spends the same cost on each edge. The least
/// remaining movement therefore stays the limiting budget through a stack.
pub(crate) fn formation_cursor(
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
        unit.movement = unit.movement.min(other.movement);
        unit.movement_start = unit.movement_start.min(other.movement_start);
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
    let exit_cost = transition_exit(rules, state, unit, unit.embarked, step, unit.movement);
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

pub fn apply_step(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    plan: StepPlan,
) -> StepOutcome {
    let actor = world.state().units().get(plan.unit).unwrap().owner;
    let mut outcome = StepOutcome::default();

    // Capture any undefended war-enemy civilians on the destination tile.
    let captives: Vec<UnitId> = runtime
        .units_at(plan.to)
        .filter(|&uid| {
            world.state().units().get(uid).is_some_and(|other| {
                other.owner != actor
                    && world.state().is_at_war(actor, other.owner)
                    && rules.unit(other.kind).flags.capturable_civilian
            })
        })
        .collect();
    for cid in captives {
        world.transfer_unit(cid, actor);
        world.edit_unit(cid, |u| {
            u.movement = MovementPoints::ZERO;
            u.standing_order = StandingOrder::None;
        });
        outcome.captured_civilians.push(cid);
    }

    // Grounded aircraft cannot hold an aerodrome against an occupying unit.
    for id in runtime.units_at(plan.to) {
        if world.state().units().get(id).is_some_and(|u| {
            rules.unit(u.kind).domain == Domain::Air && world.state().is_at_war(actor, u.owner)
        }) {
            world.remove_unit(id);
        }
    }
    move_and_spend(world, plan);

    collect_plot_rewards(rules, world, plan, actor, &mut outcome);
    outcome
}

pub(crate) fn move_and_spend(world: &mut WorldMut<'_>, plan: StepPlan) {
    let partner = world.state().units().get(plan.unit).unwrap().escort;
    world.move_formation(plan.unit, plan.to);
    let spend = |u: &mut c6_state::Unit| {
        if plan.triggers_zoc || plan.cost >= u.movement {
            u.movement = MovementPoints::ZERO;
        } else {
            u.movement = u.movement.spend(plan.cost);
        }
        u.has_moved = true;
        u.acted_this_turn = true;
        u.fortified_turns = 0;
        u.embarked = plan.next_embarked;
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

fn collect_plot_rewards(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    plan: StepPlan,
    actor: PlayerId,
    outcome: &mut StepOutcome,
) {
    // Clear barbarian camp if entered by a non-barbarian unit.
    let is_barb = modifiers::is_barbarian_player(world.state(), actor);
    if !is_barb && world.state().board().has_camp(plan.to) {
        if world.remove_camp(plan.to) {
            crate::progression::boosts::reward_camp(rules, world, actor, plan.unit);
            outcome.cleared_camp = true;
        }
    }

    // Claim tribal village if entered by a major player.
    let is_major = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.kind == c6_state::PlayerKind::Major);
    if is_major && world.state().board().has_village(plan.to) {
        if world.take_village(plan.to) {
            outcome.claimed_village = true;
            // Deterministic village reward (gold/faith/XP/heal).
            let roll = world.gameplay_rng().below(4);
            match roll {
                0 => {
                    if let Some(mut p) = world.player_mut(actor) {
                        p.gold += 4000;
                    }
                }
                1 => {
                    if let Some(mut p) = world.player_mut(actor) {
                        p.faith += 2000;
                    }
                }
                2 => {
                    world.edit_unit(plan.unit, |u| {
                        u.xp = u.xp.saturating_add(20);
                        u.hp = (u.hp + 20).min(c6_state::Unit::MAX_HP);
                    });
                }
                _ => {
                    if let Some(mut p) = world.player_mut(actor) {
                        p.gold += 7500;
                    }
                }
            }
        }
    }
}

/// Checks whether a unit can end on `plot` with same-formation friendly stacking check.
#[inline]
pub fn has_friendly_formation_conflict(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    owner: PlayerId,
    formation: FormationClass,
    plot: PlotId,
    ignore_unit: Option<UnitId>,
) -> bool {
    runtime.units_at(plot).any(|uid| {
        Some(uid) != ignore_unit
            && state
                .units()
                .get(uid)
                .is_some_and(|u| u.owner == owner && rules.unit(u.kind).formation == formation)
    })
}
