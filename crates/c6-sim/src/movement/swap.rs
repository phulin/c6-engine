use super::*;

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
                return Err(MoveError::BlockedByFriendlyStack);
            }
        }
    }
    Ok([
        prepare_directed_step(rules, state, runtime, actor, first, b.plot, true)?,
        prepare_directed_step(rules, state, runtime, actor, second, a.plot, true)?,
    ])
}
