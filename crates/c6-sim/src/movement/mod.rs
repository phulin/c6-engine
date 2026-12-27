//! Unified movement domain: step cost rules, Zone of Control, embarkation,
//! and single-step execution. All unit capabilities come from `UnitDef.flags`.

pub(crate) mod borders;
pub(crate) mod capture;
mod escorts;
pub mod exploration;
pub use escorts::can_escort;
pub(crate) use escorts::{Cursor, formation_cursor};
pub mod airlift;
mod frontier;
mod jump;
pub mod orders;
pub use jump::{can_jump, prepare_jump};
pub mod infrastructure;
pub(crate) mod navigation;
pub(crate) mod ownership;
pub(crate) mod placement;
pub(crate) mod portal_area;
mod profile;
pub(crate) mod queue;
pub mod search;
mod tactics;
pub mod transfer;
pub(crate) mod villages;
pub(crate) mod zoc;
pub use navigation::NavView;
pub use tactics::{
    AttackPosition, ObservedStop, PlannedPosition, ReachPlan, SpatialQueries, SpatialScratch,
};
pub use zoc::projects as exerts_control;

use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, Domain, TargetKind};
use c6_state::{GameState, StandingOrder, WorldMut};

/// Effective permission for a single unit, independent of the remaining
/// movement balance and the destination's ocean restriction.
pub fn can_embark(r: &CompiledRules, s: &GameState, id: UnitId) -> bool {
    s.units()
        .get(id)
        .is_some_and(|u| profile::Member::resolve(r, s, u).is_ok_and(|m| m.can_embark))
}

pub use search::{Arrival, find_path, reachable_plots, route, tactical_reach};

/// XP2 restores movement before unit creation and initialization signals.
/// Diplomatic movement already belongs to the player, whereas unit abilities,
/// training, auras and territory bonuses cannot top up the new unit's moves.
pub(crate) fn initial_movement(
    r: &CompiledRules,
    s: &GameState,
    owner: PlayerId,
    def: &c6_rules::UnitDef,
) -> MovementPoints {
    use c6_rules::{ModifierOp, Predicate};
    let leader = s.players().get(owner).and_then(|p| p.leader);
    let ctx = EvalContext::for_player(owner);
    let bonus = r
        .modifiers
        .traits(leader, TargetKind::Unit, Channel::MovementAllowance)
        .iter()
        .filter_map(|m| {
            if let ModifierOp::Add(n) = m.def.op
                && matches!(
                    m.def.predicate,
                    Predicate::RecentLiberationWar
                        | Predicate::RecentTerritorialWar
                        | Predicate::RecentSurpriseWar
                )
                && modifiers::predicate_matches(r, s, &ctx, &m.def.predicate)
            {
                Some(n)
            } else {
                None
            }
        })
        .sum();
    MovementPoints::from_whole(u32::from(def.base_movement)).add_signed_whole(bonus)
}

/// Maximum movement allowance for `unit_id` at the start of a turn.
#[inline]
pub fn max_movement(rules: &CompiledRules, state: &GameState, unit_id: UnitId) -> MovementPoints {
    let Some(u) = state.units().get(unit_id) else {
        return MovementPoints::ZERO;
    };
    formation_allowance(rules, state, u, u.embarked, NavView::Actual)
}

/// Maximum for an identified foreign unit. Exclude unseen escorts and
/// commander auras just as next-turn reach does.
pub fn observed_max_movement(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    observer: PlayerId,
) -> MovementPoints {
    formation_allowance(rules, state, u, u.embarked, NavView::Observed(observer))
}

fn formation_allowance(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    embarked: bool,
    view: NavView,
) -> MovementPoints {
    let water = if naval_lead(rules, u) {
        !profile::TileNav::live(rules, state, u.plot).land()
    } else {
        embarked
    };
    formation_moves(rules, state, u, water, false, view)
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
    parked: bool,
    view: NavView,
) -> MovementPoints {
    let moves = |v: &c6_state::Unit| {
        allowance_in(
            r,
            s,
            v,
            u.plot,
            water && r.unit(v.kind).domain == Domain::Land,
            view,
        )
    };
    if u.escort.is_none() {
        return moves(u);
    }
    let mut budget = escorts::Budget::new();
    for id in escorts::members(r, s, u, view)
        .filter(|id| !parked || r.unit(s.units().get(*id).unwrap().kind).domain != Domain::Sea)
    {
        let v = s.units().get(id).unwrap();
        budget.add(moves(v), shares_mobility(r, s, v));
    }
    budget.get()
}

fn embarked_base(r: &CompiledRules, s: &GameState, u: &c6_state::Unit) -> u32 {
    let owner = u.owner;
    let bonus = modifiers::sum_i32(
        r,
        s,
        TargetKind::Player,
        Channel::EmbarkedMovement,
        &EvalContext::for_player(owner),
    );
    let bonus = bonus + modifiers::unit_bonus(r, s, u, Channel::EmbarkedMovement);
    2 + bonus.max(0) as u32
        + s.players()
            .get(owner)
            .map_or(0, |p| (p.techs.0 & r.embark_speed_techs.0).count_ones())
}

/// Current domain's base moves before individual bonuses and escort limits.
pub fn base_moves(rules: &CompiledRules, state: &GameState, u: &c6_state::Unit) -> u32 {
    let def = rules.unit(u.kind);
    if u.embarked && !def.flags.fights_embarked {
        embarked_base(rules, state, u)
    } else {
        u32::from(def.base_movement)
    }
}

pub(crate) fn allowance(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    plot: PlotId,
    embarked: bool,
) -> MovementPoints {
    allowance_in(rules, state, u, plot, embarked, NavView::Actual)
}

pub(crate) fn allowance_in(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    plot: PlotId,
    embarked: bool,
    view: NavView,
) -> MovementPoints {
    let unit_id = u.id;
    let def = rules.unit(u.kind);
    let base = if embarked {
        embarked_base(rules, state, u)
    } else {
        def.base_movement as u32
    };
    let mut ctx = EvalContext::for_unit(u.owner, unit_id, plot);
    let owner = view
        .observer()
        .and_then(|id| state.players().get(id))
        .filter(|p| !p.visible.contains(plot.index()))
        .map_or_else(
            || state.board().owner(plot),
            |p| p.remembered[plot.index()].owner(),
        );
    let territory = borders::territory_of(state, u.owner, owner);
    ctx.friendly_territory = Some(territory == borders::Territory::Friendly);
    ctx.enemy_territory = Some(territory == borders::Territory::Enemy);
    let clear = modifiers::unit_bonus(rules, state, u, Channel::ClearTerrainStartMovement);
    let clear_bonus = if !embarked && clear > 0 {
        let tile = view
            .observer()
            .and_then(|id| state.players().get(id))
            .map_or_else(
                || profile::TileNav::live(rules, state, plot),
                |viewer| navigation::observed_tile(rules, state, viewer, plot),
            );
        clear * i32::from(tile.clear_start())
    } else {
        0
    };
    let bonus = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Unit,
        Channel::MovementAllowance,
        &ctx,
    );
    let commander =
        crate::progression::great_people::military::commanded_from(
            rules,
            state,
            u,
            plot,
            view.observer(),
        ) || crate::progression::religion::guru::guided_in(rules, state, u, plot, view.observer());
    MovementPoints::from_whole(base).add_signed_whole(
        bonus
            + clear_bonus
            + state.congress().emergency_movement(u.owner, owner)
            + i32::from(commander)
            + state.unit_grants(unit_id).training.movement(),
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
    group_zoc(
        rules,
        state,
        runtime,
        unit_id,
        dest,
        next_embarked,
        false,
        false,
    )
}
fn group_zoc(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    dest: PlotId,
    next_embarked: bool,
    parked: bool,
    arrival: bool,
) -> bool {
    let Some(u) = state.units().get(unit_id) else {
        return false;
    };
    let def = rules.unit(u.kind);
    if def.flags.ignores_zoc
        || u.escort.is_some()
            && state
                .escort_group(unit_id)
                .others(unit_id)
                .filter(|id| {
                    !parked
                        || rules.unit(state.units().get(*id).unwrap().kind).domain != Domain::Sea
                })
                .any(|id| {
                    rules
                        .unit(state.units().get(id).unwrap().kind)
                        .flags
                        .ignores_zoc
                })
    {
        return false;
    }
    // A mixed formation retains its naval domain in a coastal city
    // or canal, regardless of which member received the order.
    let domain = if next_embarked
        || (!parked
            && u.escort.is_some()
            && state
                .escort_group(unit_id)
                .others(unit_id)
                .any(|id| rules.unit(state.units().get(id).unwrap().kind).domain == Domain::Sea))
    {
        Domain::Sea
    } else {
        def.domain
    };
    zoc::at(rules, state, runtime, u, domain, dest, arrival)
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
    let mut parked = false;
    let mut lead = unit_id;
    let mut water = embarked;
    if to.index() < state.board().plot_count()
        && let Some(u) = state.units().get(unit_id)
        && let Some(land) = escorts::landing(rules, state, u)
    {
        let tile = profile::TileNav::live(rules, state, to);
        if tile.land() && !tile.sea() {
            parked = true;
            lead = land.id;
            water = !profile::TileNav::live(rules, state, from).land();
        }
    }
    group_step(
        rules,
        state,
        runtime,
        lead,
        from,
        to,
        water,
        allow_pass_through_friendly,
        parked,
        false,
        true,
    )
}

fn movement_edge(
    rules: &CompiledRules,
    state: &GameState,
    unit: &c6_state::Unit,
    from: PlotId,
    to: PlotId,
    dir: usize,
    occupants: profile::Occupants,
) -> profile::Edge {
    use profile::{Edge, TileNav};
    let b = state.board();
    Edge {
        from: TileNav::live(rules, state, from),
        to: TileNav::live(rules, state, to),
        dir,
        owner: b.owner(to),
        closed: !borders::can_enter(rules, state, unit.owner, b.owner(to)),
        guarded: zoc::Site::live(rules, state, to)
            .guarded(unit.owner, |host| state.is_at_war(unit.owner, host)),
        occupants,
    }
}

fn group_step(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    from: PlotId,
    to: PlotId,
    embarked: bool,
    allow_pass_through_friendly: bool,
    parked: bool,
    tunnel: bool,
    arrival: bool,
) -> Result<StepCost, MoveError> {
    let unit = state.units().get(unit_id).ok_or(MoveError::UnknownUnit)?;
    use profile::{Member, Occupants};
    let b = state.board();
    let dir = if tunnel {
        if !infrastructure::connected(rules, state, unit.owner, from, to) {
            return Err(MoveError::Impassable);
        }
        6
    } else {
        b.geometry()
            .direction_between(from, to)
            .ok_or(MoveError::NotAdjacent)? as usize
    };
    let mut occupants = Occupants::default();
    for id in runtime.units_at(to) {
        if id != unit_id
            && let Some(other) = state.units().get(id)
        {
            occupants.add(
                rules.unit(other.kind),
                other.owner == unit.owner,
                state.is_at_war(unit.owner, other.owner),
                rules.unit(other.kind).domain == Domain::Air
                    && state.flight(id).is_some_and(|f| f.patrol.is_some()),
            );
        }
    }
    let edge = movement_edge(rules, state, unit, from, to, dir, occupants);
    let mut step = if unit.escort.is_none() {
        Member::resolve(rules, state, unit)?.step(edge, embarked, allow_pass_through_friendly)?
    } else {
        let mut profile =
            profile::UnitMoveProfile::new(rules, state, unit).ok_or(MoveError::InvalidEscort)?;
        if parked {
            profile = profile.without_ships().ok_or(MoveError::InvalidEscort)?.0;
        }
        profile.checked_step(edge, embarked, allow_pass_through_friendly)?
    };
    step.triggers_zoc = group_zoc(
        rules,
        state,
        runtime,
        unit_id,
        to,
        step.next_embarked,
        parked,
        arrival,
    );
    Ok(step)
}

#[derive(Clone, Copy, Debug)]
pub struct StepPlan {
    pub parked: bool,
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
    parked: bool,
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
        available - formation_moves(rules, state, unit, to_water, parked, NavView::Actual)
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
    let mut cursor = Cursor::new(rules, state, *unit)?;
    cursor.select(rules, state, to)?;
    prepare_from(rules, state, runtime, &cursor, to, swapping, false)
}

pub(crate) fn prepare_from(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    cursor: &Cursor,
    to: PlotId,
    pass: bool,
    tunnel: bool,
) -> Result<StepPlan, MoveError> {
    let unit = &cursor.current;
    let unit_id = unit.id;
    if unit.movement.is_zero() {
        return Err(MoveError::NoMovement);
    }
    if let Some(mooring) = cursor.mooring {
        for id in state.escort_group(unit_id).others(unit_id) {
            let boat = state.units().get(id).ok_or(MoveError::InvalidEscort)?;
            if rules.unit(boat.kind).domain == Domain::Sea
                && has_friendly_formation_conflict(
                    rules,
                    state,
                    runtime,
                    unit.owner,
                    rules.unit(boat.kind),
                    mooring,
                    Some(id),
                )
            {
                return Err(MoveError::InvalidEscort);
            }
        }
    }
    let parked = cursor.mooring.is_some();
    let mut step = group_step(
        rules,
        state,
        runtime,
        unit_id,
        unit.plot,
        to,
        unit.embarked,
        pass,
        parked,
        tunnel,
        false,
    )?;
    step.cost = step.cost + unit.exit_cost;
    let exit_cost = transition_exit(rules, state, unit, to, step, unit.movement, parked);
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
        parked,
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
    resolve_step(rules, world, runtime, plan, true)
}

/// Airlift and Paradrop use placement followed by FinishMoves. Ordinary
/// steps and Jump also update healing eligibility.
pub(crate) fn resolve_step(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    plan: StepPlan,
    charge_formation: bool,
) -> StepOutcome {
    if plan.parked {
        for ship in world.state().escort_group(plan.unit).others(plan.unit) {
            if rules
                .unit(world.state().units().get(ship).unwrap().kind)
                .domain
                != Domain::Sea
            {
                continue;
            }
            world.break_escort(ship);
            world.edit_unit(ship, |u| u.standing_order = StandingOrder::None);
        }
    }
    let mut plan = plan;
    let before = *world.state().units().get(plan.unit).unwrap();
    enter_plot(rules, world, plan);
    // MoveTo places the moving formation before resolving occupants.
    // The first arriving member, not a subsequent captive, gets the site.
    let cleared_camp = crate::world::barbarians::enter_camp(rules, world, plan.to, plan.unit);
    let claimed_village = villages::enter(rules, world, plan.to, plan.unit);
    let captured_civilians = capture::clear(rules, world, runtime, plan.unit, plan.to);
    // Formation::MoveTo tests control after capture. Losing the last
    // Settler removes the entire defending army before this check.
    let charged_control = plan.triggers_zoc;
    plan.triggers_zoc = is_in_enemy_zoc(
        rules,
        world.state(),
        runtime,
        plan.unit,
        plan.to,
        plan.next_embarked,
    );
    if charged_control && !plan.triggers_zoc {
        let step = StepCost {
            cost: plan.cost,
            triggers_zoc: false,
            next_embarked: plan.next_embarked,
        };
        plan.exit_cost = transition_exit(
            rules,
            world.state(),
            &before,
            plan.to,
            step,
            before.movement,
            plan.parked,
        );
    }
    let attack_capable = world.state().escort_group(plan.unit).members().any(|id| {
        let d = rules.unit(world.state().units().get(id).unwrap().kind);
        d.is_combat() || d.flags.theological_attack
    });
    spend_move(
        rules,
        world,
        plan,
        charge_formation,
        charged_control && !attack_capable,
    );
    StepOutcome {
        captured_civilians,
        cleared_camp,
        claimed_village,
    }
}

pub(crate) fn move_and_spend(rules: &CompiledRules, world: &mut WorldMut<'_>, plan: StepPlan) {
    enter_plot(rules, world, plan);
    // Combat advances pay MovementCost directly. They do not run the
    // formation MoveTo operation or acquire a new movement lock.
    let exhaust = plan.triggers_zoc;
    spend_move(
        rules,
        world,
        StepPlan {
            triggers_zoc: false,
            ..plan
        },
        true,
        exhaust,
    );
}

fn enter_plot(rules: &CompiledRules, world: &mut WorldMut<'_>, plan: StepPlan) {
    let group = world.state().escort_group(plan.unit);
    world.move_formation(plan.unit, plan.to);
    for id in group.members() {
        if !world.state().flights().is_empty() {
            crate::combat::air::carrier_moved(rules, world, id, plan.to);
        }
        crate::visibility::scout_discoveries(rules, world, id);
    }
}

fn spend_move(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    plan: StepPlan,
    charge_formation: bool,
    exhaust: bool,
) {
    let group = world.state().escort_group(plan.unit);
    let arrival = world
        .state()
        .units()
        .get(plan.unit)
        .unwrap()
        .escort
        .map(|_| profile::TileNav::live(rules, world.state(), plan.to));
    let turns = placement::fortification(rules, world.state(), plan.to);
    let spend = |u: &mut c6_state::Unit| {
        // Combat formations pay the ordinary step cost even when control
        // prevents another step. Noncombat formations pay the known zone's
        // hard minimum. A newly detected source cannot change the price.
        u.moved_into_zoc = plan.triggers_zoc && charge_formation;
        if exhaust || plan.cost >= u.movement {
            u.movement = MovementPoints::ZERO;
        } else {
            u.movement = u.movement.spend(plan.cost);
        }
        u.has_moved = true;
        u.acted_this_turn = true;
        u.fortified_turns = turns;
        u.embarked = arrival.map_or(plan.next_embarked, |tile| {
            rules.unit(u.kind).domain == Domain::Land && !tile.land()
        });
        u.exit_cost = plan.exit_cost;
    };
    for id in group.members() {
        let u = world.state().units().get(id).unwrap();
        let eligible = if charge_formation {
            crate::engine::healing::after_action(rules, world.state(), u)
        } else {
            u.eligible_to_heal
        };
        world.edit_unit(id, |u| {
            spend(u);
            u.eligible_to_heal = eligible;
            if id != plan.unit {
                u.standing_order = StandingOrder::None;
            }
        });
    }
}

/// A formation may be ordered through its civilian member. All
/// members enter the tile, but its improvement can trigger only once.
pub(crate) fn activating_unit<'a>(
    rules: &CompiledRules,
    state: &'a GameState,
    id: UnitId,
) -> Option<&'a c6_state::Unit> {
    let u = state.units().get(id)?;
    state
        .escort_group(id)
        .members()
        .filter_map(|id| state.units().get(id))
        .find(|v| v.plot == u.plot && v.owner == u.owner && rules.unit(v.kind).activates_on_entry())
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

/// Use the observer's remembered bridge and terrain for proposed placements.
pub(crate) fn projected_embarked(
    r: &CompiledRules,
    s: &GameState,
    viewer: PlayerId,
    u: &c6_state::Unit,
    to: PlotId,
) -> bool {
    if u.plot == to {
        return u.embarked;
    }
    r.unit(u.kind).domain == Domain::Land
        && s.players().get(viewer).is_some_and(|p| {
            let tile = navigation::observed_tile(r, s, p, to);
            tile.water() && !tile.land()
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
    parked: bool,
) -> bool {
    let Some(dir) = s.board().geometry().direction_between(u.plot, target) else {
        return false;
    };
    let Some(member) = profile::Melee::new(r, s, u) else {
        return false;
    };
    member.can_attack(
        navigation::attack_edge(
            r,
            s,
            viewer,
            u.owner,
            navigation::observed_tile(r, s, viewer, u.plot),
            target,
            dir as usize,
        ),
        u.embarked,
        parked,
    )
}

/// TestAttackInto validates placement before resolving a religious defender.
/// The rival occupies the destination but other layers do not block entry.
pub(crate) fn religious_approach(
    r: &CompiledRules,
    s: &GameState,
    u: &c6_state::Unit,
    target: PlotId,
) -> Option<StepCost> {
    let dir = s.board().geometry().direction_between(u.plot, target)?;
    let edge = movement_edge(r, s, u, u.plot, target, dir as usize, Default::default());
    if u.escort.is_some() {
        profile::UnitMoveProfile::new(r, s, u)?
            .checked_step(edge, u.embarked, false)
            .ok()
    } else {
        profile::Member::resolve(r, s, u)
            .ok()?
            .step(edge, u.embarked, false)
            .ok()
    }
}

/// Melee resolution computes movement cost before the defender is removed.
/// Hostile occupants and defensive districts are resolved by combat. Other
/// entry restrictions still decide whether the whole group can advance.
pub(crate) fn combat_edge(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    id: UnitId,
    to: PlotId,
) -> (MovementPoints, bool) {
    use profile::{Edge, Member, Occupants, TileNav};
    let u = s.units().get(id).unwrap();
    let mut occupants = Occupants::default();
    for other in rt.units_at(to).filter_map(|id| s.units().get(id)) {
        if !s.is_at_war(u.owner, other.owner) {
            occupants.add(r.unit(other.kind), u.owner == other.owner, false, false);
        }
    }
    let edge = Edge {
        from: TileNav::live(r, s, u.plot),
        to: TileNav::live(r, s, to),
        dir: s
            .board()
            .geometry()
            .direction_between(u.plot, to)
            .expect("adjacent melee") as usize,
        closed: false,
        owner: s.board().owner(to),
        guarded: None,
        occupants,
    };
    let mut cost = MovementPoints::ZERO;
    let mut legal = true;
    let mut charge = |m: Member, embarked| {
        legal &= !occupants.conflict(m.stack);
        if let Ok(step) = m.step(edge, embarked, true) {
            cost = cost.max(step.cost);
        } else {
            legal = false;
        }
    };
    if u.escort.is_none() {
        charge(Member::resolve(r, s, u).unwrap(), u.embarked);
    } else {
        let profile = profile::UnitMoveProfile::new(r, s, u).unwrap();
        for m in profile.moving_members() {
            charge(m, m.embarked_at(edge.from));
        }
    }
    (cost, legal)
}
