//! Unified movement domain: step cost rules, Zone of Control, embarkation,
//! and single-step execution. All unit capabilities come from `UnitDef.flags`.

pub(crate) mod borders;
pub(crate) mod capture;
mod escorts;
pub mod exploration;
pub use escorts::can_escort;
pub(crate) use escorts::{
    Cursor, change_escort, escort_target, exploration_view, finish_preserving_activity,
    finish_unit_moves, formation_cursor, spend_unit_moves, technology_updated,
};
pub mod airlift;
mod frontier;
mod jump;
#[cfg(test)]
mod native_steps;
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
    AttackPosition, ObservedStop, PlannedPosition, Pursuit, ReachPlan, SpatialQueries,
    SpatialScratch,
};
pub use zoc::projects as exerts_control;

use crate::WorldMut;
use crate::modifiers::{self, Evaluation};
use crate::state::{GameState, UnitOrders};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, Domain, TargetKind};

/// Effective permission for a single unit, independent of the remaining
/// movement balance and the destination's ocean restriction.
pub fn can_embark(s: &GameState, id: UnitId) -> bool {
    s.units()
        .get(id)
        .is_some_and(|u| profile::Member::resolve(s, u).is_ok_and(|m| m.can_embark))
}

pub use search::{Arrival, find_path, reachable_plots, route, tactical_reach};

/// XP2 restores movement before unit creation and initialization signals.
/// Diplomatic movement already belongs to the player, whereas unit abilities,
/// training, auras and territory bonuses cannot top up the new unit's moves.
pub(crate) fn initial_movement(
    s: &GameState,
    owner: PlayerId,
    def: &c6_rules::UnitDef,
) -> MovementPoints {
    let bonus = Evaluation::for_player(s, owner).initial_movement_bonus();
    MovementPoints::from_whole(u32::from(def.base_movement)).add_signed_whole(bonus)
}

/// Moves restored to one unit on activation, before limiting a route by
/// the other members of its formation. XP2 reports this per unit at 0x3a3a00.
pub fn individual_movement(state: &GameState, u: &crate::state::Unit) -> MovementPoints {
    allowance(state, u, u.plot, u.embarked)
}

/// Maximum movement for the formation containing `unit_id`.
#[inline]
pub fn max_movement(state: &GameState, unit_id: UnitId) -> MovementPoints {
    let Some(u) = state.units().get(unit_id) else {
        return MovementPoints::ZERO;
    };
    if u.escort.is_none() {
        return individual_movement(state, u);
    }
    // GetMaxMoves reads each member at its own placement. A partial
    // expulsion can leave just the land unit on shore.
    let mut budget = escorts::Budget::new();
    for id in state.escort_group(unit_id).members() {
        let m = state.units().get(id).unwrap();
        budget.add(individual_movement(state, m), shares_mobility(state, m));
    }
    budget.get()
}

/// Maximum for an identified foreign unit. Exclude unseen escorts and
/// commander auras just as next-turn reach does.
pub fn observed_max_movement(
    state: &GameState,
    u: &crate::state::Unit,
    observer: PlayerId,
) -> MovementPoints {
    let rules = state.rules();
    let view = NavView::Observed(observer);
    if u.escort.is_none() {
        return allowance_in(state, u, u.plot, u.embarked, view);
    }
    let water = if rules.unit(u.kind).domain == Domain::Sea {
        !profile::TileNav::live(state, u.plot).land()
    } else {
        u.embarked
    };
    profile::UnitMoveProfile::in_view(state, u, view).map_or(MovementPoints::ZERO, |profile| {
        profile.initial(state, u, view, water, false)
    })
}

fn shares_mobility(s: &GameState, u: &crate::state::Unit) -> bool {
    modifiers::has_ability(s, u, c6_rules::RuleFlag::EscortMobility)
}
fn embarked_base(s: &GameState, u: &crate::state::Unit) -> u32 {
    let owner = u.owner;
    let bonus =
        Evaluation::for_player(s, owner).sum_i32(TargetKind::Player, Channel::EmbarkedMovement);
    2 + bonus.max(0) as u32
}

/// Current domain's base moves before individual bonuses and escort limits.
pub fn base_moves(state: &GameState, u: &crate::state::Unit) -> u32 {
    let rules = state.rules();
    let def = rules.unit(u.kind);
    if u.embarked && !def.flags.fights_embarked {
        embarked_base(state, u)
    } else {
        u32::from(def.base_movement)
    }
}

pub(crate) fn allowance(
    state: &GameState,
    u: &crate::state::Unit,
    plot: PlotId,
    embarked: bool,
) -> MovementPoints {
    allowance_in(state, u, plot, embarked, NavView::Actual)
}

pub(crate) fn allowance_in(
    state: &GameState,
    u: &crate::state::Unit,
    plot: PlotId,
    embarked: bool,
    view: NavView,
) -> MovementPoints {
    profile::Allowance::new(state, u).live(state, u, plot, embarked, view)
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
    CannotMoveTo,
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
    borders::can_enter(state, actor, plot_owner)
}

/// Checks whether `dest` is in enemy Zone of Control for `unit_id`.
pub fn is_in_enemy_zoc(
    state: &crate::state::GameState,
    unit_id: UnitId,
    dest: PlotId,
    next_embarked: bool,
) -> bool {
    group_zoc(
        state,
        unit_id,
        dest,
        next_embarked,
        false,
        false,
        PlotId::NONE,
    )
}
fn group_zoc(
    state: &crate::state::GameState,
    unit_id: UnitId,
    dest: PlotId,
    next_embarked: bool,
    parked: bool,
    arrival: bool,
    goal: PlotId,
) -> bool {
    let rules = state.rules();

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
    zoc::at(state, u, domain, dest, arrival, goal)
}

/// Evaluates whether `unit_id` can take a single directed step `from -> to`
/// (ignoring current remaining MP; callers check `can_enter` or multi-turn budget).
pub fn evaluate_step(
    state: &crate::state::GameState,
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
        && let Some(land) = escorts::landing(state, u)
    {
        let tile = profile::TileNav::live(state, to);
        if tile.land() && !tile.sea() {
            parked = true;
            lead = land.id;
            water = !profile::TileNav::live(state, from).land();
        }
    }
    let mut departure = *state.units().get(lead).ok_or(MoveError::UnknownUnit)?;
    departure.plot = from;
    departure.embarked = water;
    group_step(
        state,
        &departure,
        to,
        allow_pass_through_friendly,
        parked,
        false,
        true,
    )
}

fn movement_edge(
    state: &GameState,
    unit: &crate::state::Unit,
    from: PlotId,
    to: PlotId,
    dir: usize,
    occupants: profile::Occupants,
) -> profile::Edge {
    use profile::{Edge, TileNav};
    let b = state.board();
    let destination = TileNav::live(state, to);
    let source = TileNav::live(state, from);
    Edge {
        from: source,
        portal_river: dir == 6 && source.portal_river(b.geometry(), from, to),
        offshore: destination.offshore(b.geometry(), from, |p| TileNav::live(state, p)),
        to: destination,
        dir,
        owner: b.owner(to),
        closed: !borders::can_enter(state, unit.owner, b.owner(to)),
        guarded: zoc::Site::live(state, to)
            .guarded(unit.owner, |host| state.is_at_war(unit.owner, host)),
        occupants,
    }
}

fn group_step(
    state: &GameState,
    unit: &crate::state::Unit,
    to: PlotId,
    allow_pass_through_friendly: bool,
    parked: bool,
    tunnel: bool,
    arrival: bool,
) -> Result<StepCost, MoveError> {
    let rules = state.rules();
    // Live movement reprices each crossing from the last step, including
    // transit through a friendly stack before the board is updated.
    let (unit_id, from, embarked) = (unit.id, unit.plot, unit.embarked);
    if !orders::accepts_move_to(rules, unit) {
        return Err(MoveError::CannotMoveTo);
    }
    use profile::{Member, Occupants};
    let b = state.board();
    let dir = if tunnel {
        if !infrastructure::connected(state, from, to) {
            return Err(MoveError::Impassable);
        }
        6
    } else if from == to && !arrival {
        // A cached one-node route pays the tile without crossing an edge.
        7
    } else {
        b.geometry()
            .direction_between(from, to)
            .ok_or(MoveError::NotAdjacent)? as usize
    };
    let mut occupants = Occupants::default();
    for id in state.units_at(to) {
        if id != unit_id
            && let Some(other) = state.units().get(id)
        {
            // Placement rechecks the live embarkation state. A path
            // issued on land can become illegal after boarding at sea.
            if embarked
                && other.embarked
                && state.is_at_war(unit.owner, other.owner)
                && rules.unit(unit.kind).layer_mask() == rules.unit(other.kind).layer_mask()
            {
                return Err(MoveError::BlockedByEnemy);
            }
            occupants.add(
                rules.unit(other.kind),
                other.owner == unit.owner,
                state.is_at_war(unit.owner, other.owner),
                rules.unit(other.kind).domain == Domain::Air
                    && state.flight(id).is_some_and(|f| f.patrol.is_some()),
            );
        }
    }
    if !arrival {
        occupants.allow_religious_transit();
    }
    let edge = movement_edge(state, unit, from, to, dir, occupants);
    let step = if unit.escort.is_none() {
        Member::resolve(state, unit)?.step(edge, embarked, allow_pass_through_friendly)?
    } else {
        let mut profile =
            profile::UnitMoveProfile::new(state, unit).ok_or(MoveError::InvalidEscort)?;
        if parked {
            profile = profile.without_ships().ok_or(MoveError::InvalidEscort)?.0;
        }
        profile.checked_step(edge, embarked, allow_pass_through_friendly)?
    };
    Ok(StepCost {
        cost: step.cost,
        next_embarked: step.next_embarked,
        triggers_zoc: group_zoc(
            state,
            unit_id,
            to,
            step.next_embarked,
            parked,
            arrival,
            PlotId::NONE,
        ),
    })
}

#[derive(Clone, Copy, Debug)]
pub struct StepPlan {
    pub parked: bool,
    pub unit: UnitId,
    pub from: PlotId,
    pub to: PlotId,
    pub cost: MovementPoints,
    pub triggers_zoc: bool,
    pub next_embarked: bool,
}

pub fn prepare_step(
    state: &crate::state::GameState,
    actor: PlayerId,
    unit_id: UnitId,
    to: PlotId,
) -> Result<StepPlan, MoveError> {
    prepare_directed_step(state, actor, unit_id, to, false)
}

mod swap;
pub use swap::prepare_swap;
pub(crate) use swap::{start_swap, swap_partner};

pub(crate) fn prepare_directed_step(
    state: &crate::state::GameState,
    actor: PlayerId,
    unit_id: UnitId,
    to: PlotId,
    capture: bool,
) -> Result<StepPlan, MoveError> {
    let unit = state.units().get(unit_id).ok_or(MoveError::UnknownUnit)?;
    if unit.owner != actor {
        return Err(MoveError::NotOwned);
    }
    if unit.plot == to {
        return Err(MoveError::NotAdjacent);
    }
    // AttackInto resolves before the ordinary ZoC movement stop.
    let mut cursor = Cursor::new(state, *unit)?;
    if capture && cursor.current.moved_into_zoc {
        cursor.current = escorts::balance_in(state, *unit, NavView::Actual)?;
    }
    cursor.select(state, to)?;
    prepare_from(state, &cursor, to, false, false)
}

pub(crate) fn prepare_from(
    state: &crate::state::GameState,
    cursor: &Cursor,
    to: PlotId,
    pass: bool,
    tunnel: bool,
) -> Result<StepPlan, MoveError> {
    let rules = state.rules();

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
                    state,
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
    let edge = group_step(state, unit, to, pass, parked, tunnel, false)?;
    let mut step = StepPlan {
        parked,
        unit: unit_id,
        from: unit.plot,
        to,
        cost: edge.cost,
        triggers_zoc: edge.triggers_zoc,
        next_embarked: edge.next_embarked,
    };
    if step.triggers_zoc || unit.embarked != step.next_embarked {
        step.charge_control(state, unit, pass);
    }
    // Civ VI minimum 1-tile move rule: unmoved unit with full starting MP can enter any adjacent passable tile.
    let allowance = if !unit.has_moved {
        unit.movement_start
    } else {
        MovementPoints::MAX
    };
    if !unit.movement.can_enter(step.cost, allowance) {
        return Err(MoveError::InsufficientMovement);
    }
    Ok(step)
}

impl StepPlan {
    // MoveTo charges control in the departure domain. Placement
    // recomputes the movement lock in the arrival domain.
    pub(crate) fn charge_control(
        &mut self,
        state: &GameState,
        unit: &crate::state::Unit,
        pass: bool,
    ) {
        if state.escort_group(self.unit).members().any(|id| {
            let d = state.rules().unit(state.units().get(id).unwrap().kind);
            !(self.parked && d.domain == Domain::Sea)
                && (d.is_combat() || d.flags.theological_attack)
        }) {
            return;
        }
        // A controller on the destination exempts the approach unless
        // crossing a full stack.
        let goal = match unit.orders.kind() {
            Some(crate::state::UnitOperation::MoveTo { destination, .. }) if !pass => destination,
            _ => PlotId::NONE,
        };
        if group_zoc(
            state,
            self.unit,
            self.to,
            unit.embarked,
            self.parked,
            false,
            goal,
        ) {
            self.cost = self.cost.max(unit.movement);
        }
    }
}

pub fn apply_step(world: &mut WorldMut<'_>, plan: StepPlan) -> Vec<UnitId> {
    resolve_step(world, plan, true)
}

/// Airlift and Paradrop use placement followed by FinishMoves. Ordinary
/// steps and Jump also update healing eligibility.
pub(crate) fn resolve_step(
    world: &mut WorldMut<'_>,

    plan: StepPlan,
    charge_formation: bool,
) -> Vec<UnitId> {
    let rules = world.rules();
    #[cfg(test)]
    if let Some(steps) = &mut world.runtime_mut().traced_steps {
        steps.push(plan.to);
    }
    if plan.parked {
        for ship in world.state().escort_group(plan.unit).others(plan.unit) {
            if rules
                .unit(world.state().units().get(ship).unwrap().kind)
                .domain
                != Domain::Sea
            {
                continue;
            }
            change_escort(world, ship, None);
            world.set_unit_orders(ship, UnitOrders::IDLE);
        }
    }
    let mut plan = plan;
    enter_plot(world, plan, true);
    crate::world::barbarians::enter_camp(world, plan.to, plan.unit);
    let captured_civilians = capture::clear(world, plan.unit, plan.to);
    // Formation::MoveTo tests control after capture. Losing the last
    // Settler removes the entire defending army before this check.
    plan.triggers_zoc = is_in_enemy_zoc(world.state(), plan.unit, plan.to, plan.next_embarked);
    spend_move(world, plan, charge_formation, false);
    captured_civilians
}

pub(crate) fn finish_advance(world: &mut WorldMut<'_>, plan: StepPlan) {
    enter_plot(world, plan, false);
    // The approach was paid before processing captives. Placement can
    // exhaust remaining moves in a ZoC without acquiring a movement lock.
    spend_move(
        world,
        StepPlan {
            cost: MovementPoints::ZERO,
            triggers_zoc: false,
            ..plan
        },
        false,
        plan.triggers_zoc,
    );
}

fn enter_plot(world: &mut WorldMut<'_>, plan: StepPlan, visit: bool) {
    let rules = world.rules();
    let group = world.state().escort_group(plan.unit);
    // Standard 44, 142577. The warrior's sight and village reward precede
    // the second member's discovery of a sea, which consumes a naming draw.
    for id in group.members() {
        world.move_one(id, plan.to);
        if visit && world.board().has_goody(plan.to) {
            villages::enter(world, plan.to, id);
        }
    }
    for id in group.members() {
        world.invalidate_blocked_waypoints(id);
        let u = world.state().units().get(id).unwrap();
        let embarked = if u.escort.is_some() {
            rules.unit(u.kind).domain == Domain::Land
                && !profile::TileNav::live(world.state(), plan.to).land()
        } else {
            plan.next_embarked
        };
        placement::change_domain(world, id, plan.from, embarked);
        if !world.state().flights().is_empty() {
            crate::combat::air::carrier_moved(world, id, plan.to);
        }
    }
}

fn spend_move(world: &mut WorldMut<'_>, plan: StepPlan, charge_formation: bool, exhaust: bool) {
    let group = world.state().escort_group(plan.unit);
    let turns = placement::fortification(world.state(), plan.to);
    for id in group.members() {
        let u = world.state().units().get(id).unwrap();
        let eligible = if charge_formation {
            crate::engine::healing::after_action(world.state(), u)
        } else {
            u.eligible_to_heal
        };
        world.finish_unit_step(
            id,
            plan.cost,
            turns,
            plan.triggers_zoc,
            charge_formation,
            exhaust,
        );
        world.set_unit_eligible_to_heal(id, eligible);
    }
}

/// A formation may be ordered through its civilian member. All
/// members enter the tile, but its improvement can trigger only once.
pub(crate) fn activating_unit<'a>(
    state: &'a GameState,
    id: UnitId,
) -> Option<&'a crate::state::Unit> {
    let rules = state.rules();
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
    state: &crate::state::GameState,
    owner: PlayerId,
    def: &c6_rules::UnitDef,
    plot: PlotId,
    ignore_unit: Option<UnitId>,
) -> bool {
    state.units_at(plot).any(|uid| {
        Some(uid) != ignore_unit
            && state.units().get(uid).is_some_and(|u| {
                u.owner == owner && state.rules().unit(u.kind).stack_bit() == def.stack_bit()
            })
    })
}

/// Proposed placements use the current bridge on explored water.
pub(crate) fn projected_embarked(
    s: &GameState,
    viewer: PlayerId,
    u: &crate::state::Unit,
    to: PlotId,
) -> bool {
    let r = s.rules();
    if u.plot == to {
        return u.embarked;
    }
    r.unit(u.kind).domain == Domain::Land
        && s.players().get(viewer).is_some_and(|p| {
            let tile = navigation::observed_tile(s, p, to);
            tile.water() && !tile.land()
        })
}

/// Mixed formations park their ships on landing, except on plots
/// like a coastal city center where both domains may enter.
pub(crate) fn projected_mooring(s: &GameState, viewer: PlayerId, to: PlotId) -> bool {
    s.players().get(viewer).is_some_and(|p| {
        let tile = navigation::observed_tile(s, p, to);
        tile.land() && !tile.sea()
    })
}

// The range check already validated any non-adjacent tunnel link.
fn combat_direction(s: &GameState, from: PlotId, to: PlotId) -> usize {
    s.board()
        .geometry()
        .direction_between(from, to)
        .map_or(6, |d| d as usize)
}

/// Test the attack edge independently of occupancy. The defender itself
/// would make a normal movement step fail. Embarkation cannot be an attack.
pub(crate) fn melee_approach(
    s: &GameState,
    viewer: &crate::state::Player,
    u: &crate::state::Unit,
    target: PlotId,
    parked: bool,
) -> bool {
    let dir = combat_direction(s, u.plot, target);
    let Some(member) = profile::Melee::new(s, u) else {
        return false;
    };
    member.can_attack(
        navigation::attack_edge(s, viewer, u.owner, u.plot, target, dir),
        u.embarked,
        parked,
    )
}

/// TestAttackInto validates placement before resolving a religious defender.
/// The rival occupies the destination but other layers do not block entry.
pub(crate) fn religious_approach(
    s: &GameState,
    u: &crate::state::Unit,
    target: PlotId,
) -> Option<profile::TerrainStep> {
    let dir = combat_direction(s, u.plot, target);
    let edge = movement_edge(s, u, u.plot, target, dir, Default::default());
    if u.escort.is_some() {
        profile::UnitMoveProfile::new(s, u)?
            .checked_step(edge, u.embarked, false)
            .ok()
    } else {
        profile::Member::resolve(s, u)
            .ok()?
            .step(edge, u.embarked, false)
            .ok()
    }
}

/// Melee charges the formation from its location after combat and disposition.
/// Hostile occupants and defensive districts are resolved by combat.
pub(crate) fn combat_edge(
    state: &crate::state::GameState,
    id: UnitId,
    to: PlotId,
) -> (MovementPoints, bool) {
    let r = state.rules();

    use profile::{Member, Occupants};
    let u = state.units().get(id).unwrap();
    let mut occupants = Occupants::default();
    for other in state.units_at(to).filter_map(|id| state.units().get(id)) {
        // A captured district's former occupants may have retreated
        // since the runtime last indexed this plot.
        if other.plot == to && !state.is_at_war(u.owner, other.owner) {
            occupants.add(r.unit(other.kind), u.owner == other.owner, false, false);
        }
    }
    // Liberation may expel the attacker before the advance. A city
    // edge ignores both directional costs (rivers and cliffs).
    let dir = if state.city_at_plot(to).is_some() {
        0
    } else {
        combat_direction(state, u.plot, to)
    };
    let mut edge = movement_edge(state, u, u.plot, to, dir, occupants);
    edge.closed = false;
    edge.guarded = None;
    let mut cost = MovementPoints::ZERO;
    // A controller can liberate the city during capture. Placement
    // cannot enter another player's city even with open borders.
    let mut legal = state
        .city_at_plot(to)
        .is_none_or(|(_, city)| city.owner == u.owner);
    let mut charge = |m: Member, embarked| {
        legal &= !occupants.conflict(m.stack);
        if let Ok(step) = m.step(edge, embarked, true) {
            cost = cost.max(step.cost);
        } else {
            legal = false;
        }
    };
    if u.escort.is_none() {
        charge(Member::resolve(state, u).unwrap(), u.embarked);
    } else {
        let profile = profile::UnitMoveProfile::new(state, u).unwrap();
        for m in profile.moving_members() {
            charge(m, m.embarked_at(edge.from));
        }
    }
    (cost, legal)
}
