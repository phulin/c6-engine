use super::*;
use crate::state::Unit;

/// A tactical preview requires a complete exchange.
pub fn prepare_swap(
    state: &crate::state::GameState,
    actor: PlayerId,
    first: UnitId,
    to: PlotId,
) -> Result<[StepPlan; 2], MoveError> {
    let second = swap_partner(state, actor, first, to)?;
    let a = state.units().get(first).unwrap();
    let b = state.units().get(second).unwrap();
    let outward = first_step(state, a, to, search::MovementPolicy::SWAP)?;
    let back = first_step(state, b, a.plot, search::MovementPolicy::SWAP)?;
    Ok([outward, back])
}

pub(crate) fn swap_partner(
    state: &crate::state::GameState,
    actor: PlayerId,
    first: UnitId,
    to: PlotId,
) -> Result<UnitId, MoveError> {
    let a = state.units().get(first).ok_or(MoveError::UnknownUnit)?;
    if a.owner != actor {
        return Err(MoveError::NotOwned);
    }
    if a.movement.is_zero() {
        return Err(MoveError::NoMovement);
    }
    if a.plot.is_none()
        || to.index() >= state.board().plot_count()
        || !state.board().geometry().is_adjacent(a.plot, to)
    {
        return Err(MoveError::InvalidSwap);
    }
    // GetSwapUnit scans the destination layer in arrival order.
    // The stack bit encodes both the layer and formation class.
    for id in state.units_at(to) {
        let Some(b) = state.units().get(id) else {
            continue;
        };
        if b.owner == actor
            && b.hp > 0
            && state.rules().unit(a.kind).stack_bit() == state.rules().unit(b.kind).stack_bit()
            && can_exchange(state, a, b).is_ok()
        {
            return Ok(id);
        }
    }
    Err(MoveError::InvalidSwap)
}

fn can_exchange(state: &crate::state::GameState, a: &Unit, b: &Unit) -> Result<(), MoveError> {
    // GetSwapUnit tests both named units before consulting either
    // formation. A mobility escort cannot supply this individual balance.
    if a.movement.is_zero() || b.movement.is_zero() || a.moved_into_zoc || b.moved_into_zoc {
        return Err(MoveError::NoMovement);
    }
    if b.movement < super::individual_movement(state, b) {
        // The returning unit must also afford the origin's raw plot cost,
        // before road discounts and personal movement exemptions.
        let board = state.board();
        let raw = if state.city_at_plot(a.plot).is_some() {
            1
        } else {
            1 + u32::from(board.is_hills(a.plot))
                + 2 * u32::from(state.derived().map.tile(a.plot).polder)
                + board
                    .landmark(a.plot)
                    .map_or(board.feature(a.plot).movement_surcharge(), |l| {
                        l.surcharge as u32
                    })
        };
        if b.movement < MovementPoints::from_whole(raw) {
            return Err(MoveError::InsufficientMovement);
        }
    }
    // TestMoveTo accepts a route starting next turn. Only Start checks
    // the live movement budget and the caller's danger restrictions.
    let mut paths = SpatialQueries::new(state, a.owner);
    for (unit, goal) in [(a, b.plot), (b, a.plot)] {
        if paths
            .ordered(unit.id, goal, search::MovementPolicy::SWAP)
            .is_none()
        {
            return Err(MoveError::InvalidSwap);
        }
    }
    Ok(())
}

fn first_step(
    state: &GameState,
    unit: &Unit,
    goal: PlotId,
    policy: search::MovementPolicy<'_>,
) -> Result<StepPlan, MoveError> {
    let mut cursor = Cursor::new(state, *unit)?;
    let mut paths = SpatialQueries::new(state, unit.owner);
    let next = paths
        .ordered(unit.id, goal, policy)
        .and_then(|p| p.first())
        .ok_or(MoveError::InvalidSwap)?;
    if !next.tunnel {
        cursor.select(state, next.plot)?;
    }
    prepare_from(state, &cursor, next.plot, true, next.tunnel)
}

/// SwapUnits::Start calls MoveTo once per formation. The return route
/// sees the first placement and may start with a detour (Windows 52, T443).
pub(crate) fn start_swap(w: &mut WorldMut<'_>, first: UnitId, second: UnitId, avoid_danger: bool) {
    use search::MovementPolicy;
    let from = w.unit(first).plot;
    let to = w.unit(second).plot;
    for (unit, goal) in [(first, to), (second, from)] {
        for member in w.state().escort_group(unit).members() {
            orders::clear(w, member, true);
        }
        let state = w.state();
        let mut policy = if avoid_danger {
            let projected = MovementPolicy::projected(false, true, true);
            state
                .initial_danger
                .as_deref()
                .map_or(projected, |d| projected.avoiding(d))
        } else {
            MovementPolicy::MOVE
        };
        if unit == first {
            policy = policy.ignoring_stacking();
        }
        if let Ok(step) = first_step(state, w.unit(unit), goal, policy) {
            apply_step(w, step);
        }
    }
}
