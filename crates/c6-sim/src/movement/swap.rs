use super::*;

/// A tactical preview requires a complete exchange.
pub fn prepare_swap(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    first: UnitId,
    second: UnitId,
) -> Result<[StepPlan; 2], MoveError> {
    let plan = prepare_swap_order(rules, state, runtime, actor, first, second)?;
    match plan.steps {
        [Some(outward), Some(back)] => Ok([outward, back]),
        [None, _] => Err(MoveError::InsufficientMovement),
        [Some(_), None] => Err(MoveError::BlockedByFriendlyStack),
    }
}

pub(crate) struct SwapPlan {
    pub units: [UnitId; 2],
    pub steps: [Option<StepPlan>; 2],
}

pub(crate) fn prepare_swap_order(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    first: UnitId,
    second: UnitId,
) -> Result<SwapPlan, MoveError> {
    let a = state.units().get(first).ok_or(MoveError::UnknownUnit)?;
    let b = state.units().get(second).ok_or(MoveError::UnknownUnit)?;
    if a.owner != actor || b.owner != actor {
        return Err(MoveError::NotOwned);
    }
    let g = state.board().geometry();
    if !g.is_adjacent(a.plot, b.plot)
        || rules.unit(a.kind).stack_bit() != rules.unit(b.kind).stack_bit()
    {
        return Err(MoveError::InvalidSwap);
    }
    // GetSwapUnit tests both named units before consulting either
    // formation. A mobility escort cannot supply this individual balance.
    if a.movement.is_zero() || b.movement.is_zero() || a.moved_into_zoc || b.moved_into_zoc {
        return Err(MoveError::NoMovement);
    }
    if b.movement < allowance(rules, state, b, b.plot, b.embarked) {
        // The returning unit must also afford the origin's raw plot cost,
        // before road discounts and personal movement exemptions.
        let board = state.board();
        let raw = if state.city_at_plot(a.plot).is_some() {
            1
        } else {
            1 + u32::from(board.is_hills(a.plot))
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
        for uid in runtime.units_at(to) {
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
    // GetSwapUnit can find a legal path that starts next turn. Start
    // clears both queues but cannot move the partner into the issuer's
    // still-occupied plot (Standard seed 46, event 56785).
    let outward = match prepare_directed_step(rules, state, runtime, actor, first, b.plot, true) {
        Ok(step) => Some(step),
        Err(MoveError::InsufficientMovement) => None,
        Err(e) => return Err(e),
    };
    let back = match prepare_directed_step(rules, state, runtime, actor, second, a.plot, true) {
        Ok(step) => Some(step),
        // Standard 45, 141572. The settler has moves but its escort
        // has finished. The return path can start next turn, so the
        // builder enters their plot and neither partner moves back.
        Err(MoveError::NoMovement) if b.escort.is_some() => {
            evaluate_step(
                rules, state, runtime, second, b.plot, a.plot, b.embarked, true,
            )?;
            None
        }
        Err(e) => return Err(e),
    };
    Ok(SwapPlan {
        units: [first, second],
        steps: [
            outward,
            back.filter(|_| outward.is_some() && !blocked_return),
        ],
    })
}
