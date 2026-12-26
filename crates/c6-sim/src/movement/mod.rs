//! Unified movement domain: step cost rules, Zone of Control, embarkation,
//! and single-step execution. All unit capabilities come from `UnitDef.flags`.

pub mod infrastructure;
pub mod search;

use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, Domain, Feature, FormationClass, TargetKind, Terrain};
use c6_state::{GameState, StandingOrder, WorldMut};

pub use search::{find_path, reachable_plots};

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
    let own = allowance(rules, state, u, embarked);
    u.escort
        .and_then(|id| state.units().get(id))
        .map_or(own, |other| {
            own.min(allowance(rules, state, other, embarked))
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
    embarked: bool,
) -> MovementPoints {
    let unit_id = u.id;
    let def = rules.unit(u.kind);
    let base = if embarked {
        2
    } else {
        def.base_movement as u32
    };
    let ctx = EvalContext::for_unit(u.owner, unit_id, u.plot);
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
    let mut step = individual_step(
        rules,
        state,
        runtime,
        unit_id,
        from,
        to,
        embarked,
        allow_pass_through_friendly,
    )?;
    if let Some(partner) = unit.escort {
        let other = individual_step(
            rules,
            state,
            runtime,
            partner,
            from,
            to,
            embarked,
            allow_pass_through_friendly,
        )?;
        if other.next_embarked != step.next_embarked {
            return Err(MoveError::InvalidEscort);
        }
        step.cost = step.cost.max(other.cost);
        step.triggers_zoc |= other.triggers_zoc;
    }
    Ok(step)
}

#[inline]
fn individual_step(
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
    let def = rules.unit(unit.kind);
    let board = state.board();
    let dir = board
        .geometry()
        .direction_between(from, to)
        .ok_or(MoveError::NotAdjacent)?;

    let to_terrain = board.terrain(to);
    let to_feature = board.feature(to);
    if to_terrain == Terrain::Mountain || to_feature == Feature::Ice {
        return Err(MoveError::Impassable);
    }

    if !def.flags.ignores_closed_borders && !can_enter_territory(state, unit.owner, board.owner(to))
    {
        return Err(MoveError::ClosedBorders);
    }

    let player = state
        .players()
        .get(unit.owner)
        .ok_or(MoveError::UnknownUnit)?;
    let bridge = to_terrain.is_water()
        && def.domain == Domain::Land
        && infrastructure::bridge(rules, state, to);
    let to_is_water = to_terrain.is_water() && !bridge;
    let to_is_city = state.city_at_plot(to).is_some();

    let mut next_embarked = embarked;
    let mut embark_transition = false;

    match def.domain {
        Domain::Land => {
            if to_is_water {
                let can_embark = rules.embark_tech.is_some_and(|t| player.has_tech(t));
                if !can_embark {
                    return Err(MoveError::CannotEmbark);
                }
                if to_terrain == Terrain::Ocean
                    && !def.flags.can_enter_ocean
                    && !rules.ocean_tech.is_some_and(|t| player.has_tech(t))
                {
                    return Err(MoveError::CannotEnterOcean);
                }
                if !embarked {
                    if !to_is_city
                        && board.has_cliff_edge(from, dir)
                        && !modifiers::has_ability(
                            rules,
                            state,
                            unit,
                            c6_rules::RuleFlag::ScaleCliffs,
                        )
                    {
                        return Err(MoveError::CliffBlocked);
                    }
                    embark_transition = true;
                    next_embarked = true;
                }
            } else if embarked {
                if !to_is_city
                    && board.has_cliff_edge(from, dir)
                    && !modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::ScaleCliffs)
                {
                    return Err(MoveError::CliffBlocked);
                }
                embark_transition = true;
                next_embarked = false;
            }
        }
        Domain::Sea => {
            if !to_is_water && !to_is_city && !infrastructure::canal(rules, state, to) {
                return Err(MoveError::Impassable);
            }
            if to_terrain == Terrain::Ocean
                && !def.flags.can_enter_ocean
                && !rules.ocean_tech.is_some_and(|t| player.has_tech(t))
            {
                return Err(MoveError::CannotEnterOcean);
            }
            next_embarked = false;
        }
        Domain::Air => return Err(MoveError::Impassable),
    }

    // Check enemy city blocking non-capturable units (combat handles attacks into enemy cities).
    if let Some((_, city)) = state.city_at_plot(to)
        && state.is_at_war(unit.owner, city.owner)
    {
        return Err(MoveError::BlockedByEnemy);
    }

    // Check occupants on `to`.
    for other_id in runtime.units_at(to) {
        if other_id == unit_id {
            continue;
        }
        let Some(other) = state.units().get(other_id) else {
            continue;
        };
        if other.owner == unit.owner {
            if !allow_pass_through_friendly && rules.unit(other.kind).formation == def.formation {
                return Err(MoveError::BlockedByFriendlyStack);
            }
        } else if state.is_at_war(unit.owner, other.owner) {
            let other_def = rules.unit(other.kind);
            if other_def.domain == Domain::Air && def.is_combat() {
                continue;
            }
            // Only combat units can capture undefended enemy civilians by walking onto them.
            if !(def.is_combat() && other_def.flags.capturable_civilian) {
                return Err(MoveError::BlockedByEnemy);
            }
        } else {
            // Neutral unit blocks entering the plot for same formation class.
            if rules.unit(other.kind).formation == def.formation {
                return Err(MoveError::BlockedByEnemy);
            }
        }
    }

    // Compute directed step cost using Civ VI's regular / soft_max / hard_min model.
    let mut regular_whole: u32 = 1;
    if !to_is_water {
        if board.is_hills(to)
            && !def.flags.ignores_hills
            && !modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::IgnoreHills)
        {
            regular_whole += 1;
        }
        let feat_cost = to_feature.movement_surcharge();
        if feat_cost > 0
            && !(matches!(to_feature, Feature::Woods | Feature::Rainforest)
                && (def.flags.ignores_woods
                    || modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::IgnoreWoods)))
        {
            regular_whole += feat_cost;
        }
    }
    let crosses_river =
        !to_is_water && !board.terrain(from).is_water() && board.has_river_edge(from, dir);
    if crosses_river && !to_is_city {
        regular_whole += 2;
    }
    if embark_transition
        && !def.flags.free_disembark
        && !to_is_city
        && state.city_at_plot(from).is_none()
    {
        regular_whole += 2;
    }

    let mut cost = MovementPoints::from_whole(regular_whole);

    // Soft-max caps: cities and roads.
    if bridge {
        cost = MovementPoints::HALF;
    } else if to_is_city {
        cost = cost.min(MovementPoints::ONE);
    } else if !to_is_water && !embark_transition {
        if let Some(road_cost) = board.route(from).edge_cost(board.route(to), crosses_river) {
            cost = cost.min(road_cost);
        }
    }

    let triggers_zoc = is_in_enemy_zoc(rules, state, runtime, unit_id, to, next_embarked);

    Ok(StepCost {
        cost: cost.max(MovementPoints::QUARTER),
        triggers_zoc,
        next_embarked,
    })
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
        swapping,
    )?;
    step.cost = step.cost + unit.exit_cost;
    let exit_cost = transition_exit(rules, state, unit, unit.embarked, step, unit.movement);
    // Civ VI minimum 1-tile move rule: unmoved unit with full starting MP can enter any adjacent passable tile.
    let allowance = if !unit.has_moved {
        unit.movement_start
    } else {
        MovementPoints::MAX
    };
    if let Some(id) = unit.escort {
        let other = state.units().get(id).ok_or(MoveError::InvalidEscort)?;
        let full = if other.has_moved {
            MovementPoints::MAX
        } else {
            other.movement_start
        };
        if !other.movement.can_enter(step.cost, full) {
            return Err(MoveError::InsufficientMovement);
        }
    }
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

    collect_plot_rewards(world, plan, actor, &mut outcome);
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
    world: &mut WorldMut<'_>,
    plan: StepPlan,
    actor: PlayerId,
    outcome: &mut StepOutcome,
) {
    // Clear barbarian camp if entered by a non-barbarian unit.
    let is_barb = modifiers::is_barbarian_player(world.state(), actor);
    if !is_barb && world.state().board().has_camp(plan.to) {
        if world.remove_camp(plan.to) {
            crate::progression::ages::record(world, actor, crate::progression::ages::Moment::Camp);
            outcome.cleared_camp = true;
            // Standard Gathering Storm camp dispersal gold reward: +40 gold.
            if let Some(p) = world.player_mut(actor) {
                p.gold += 4000;
            }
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
                    if let Some(p) = world.player_mut(actor) {
                        p.gold += 4000;
                    }
                }
                1 => {
                    if let Some(p) = world.player_mut(actor) {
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
                    if let Some(p) = world.player_mut(actor) {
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
