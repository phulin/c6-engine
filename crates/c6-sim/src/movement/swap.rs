use super::*;
use crate::state::Unit;

/// A tactical preview requires a complete exchange.
pub fn prepare_swap(
    state: &crate::state::GameState,
    actor: PlayerId,
    first: UnitId,
    to: PlotId,
) -> Result<[StepPlan; 2], MoveError> {
    match prepare_swap_order(state, actor, first, to)?.1 {
        [Some(outward), Some(back)] => Ok([outward, back]),
        [None, _] => Err(MoveError::InsufficientMovement),
        [Some(_), None] => Err(MoveError::BlockedByFriendlyStack),
    }
}

pub(crate) fn prepare_swap_order(
    state: &crate::state::GameState,
    actor: PlayerId,
    first: UnitId,
    to: PlotId,
) -> Result<(UnitId, [Option<StepPlan>; 2]), MoveError> {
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
            && let Ok(steps) = exchange(state, a, b)
        {
            return Ok((id, steps));
        }
    }
    Err(MoveError::InvalidSwap)
}

fn exchange(
    state: &crate::state::GameState,
    a: &Unit,
    b: &Unit,
) -> Result<[Option<StepPlan>; 2], MoveError> {
    let (state, rules) = (state, state.rules());
    let (first, second, actor) = (a.id, b.id, a.owner);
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
    let mut blocked_return = false;
    for (id, other, to) in [(first, second, b.plot), (second, first, a.plot)] {
        let incoming = state.escort_group(id);
        let leaving = state.escort_group(other);
        for uid in state.units_at(to) {
            if leaving
                .members()
                .chain(incoming.members())
                .any(|m| m == uid)
            {
                continue;
            }
            let occupant = state.units().get(uid).unwrap();
            if occupant.owner == actor
                && incoming.members().any(|m| {
                    rules.unit(state.units().get(m).unwrap().kind).stack_bit()
                        == rules.unit(occupant.kind).stack_bit()
                })
            {
                // SwapUnits::Start allows the outward move to stack
                // beside another unit in the partner's slot (Standard
                // 51880). The ordinary return still needs room (46133).
                if rules.unit(occupant.kind).stack_bit() != rules.unit(a.kind).stack_bit() {
                    return Err(MoveError::BlockedByFriendlyStack);
                }
                if id == second {
                    blocked_return = true;
                }
            }
        }
    }
    // SwapUnits invokes MoveTo once per formation. Even adjacent
    // destinations can have a cheaper first step via a district and
    // a road (Windows 54, 1679329). Flag 4 permits the occupied goal.
    let mut paths = SpatialQueries::new(state, actor);
    let mut step = |unit: &Unit, goal| {
        let mut cursor = Cursor::new(state, *unit)?;
        let next = paths
            .ordered(unit.id, goal, search::MovementPolicy::SWAP)
            .and_then(|p| p.first())
            .ok_or(MoveError::InvalidSwap)?;
        if !next.tunnel {
            cursor.select(state, next.plot)?;
        }
        prepare_from(state, &cursor, next.plot, true, next.tunnel)
    };
    // GetSwapUnit can find a legal path that starts next turn. Start
    // clears both queues but cannot move the partner into the issuer's
    // still-occupied plot (Standard seed 46, event 56785).
    let outward = match step(a, b.plot) {
        Ok(step) => Some(step),
        Err(MoveError::InsufficientMovement) => None,
        Err(e) => return Err(e),
    };
    let back = match step(b, a.plot) {
        Ok(step) => Some(step),
        // Standard 45, 141572. The settler has moves but its escort
        // has finished. The return path can start next turn, so the
        // builder enters their plot and neither partner moves back.
        Err(MoveError::NoMovement) if b.escort.is_some() => {
            evaluate_step(state, second, b.plot, a.plot, b.embarked, true)?;
            None
        }
        Err(e) => return Err(e),
    };
    Ok([
        outward,
        back.filter(|_| outward.is_some() && !blocked_return),
    ])
}
