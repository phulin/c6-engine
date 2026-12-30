use super::*;

/// Earliest legal stops within one or two activations, excluding the origin.
/// The returned slice reuses runtime storage and lives until the next search.
pub fn tactical_reach<'a>(
    r: &CompiledRules,
    state: &GameState,
    rt: &'a mut SimRuntime,
    unit: UnitId,
    view: NavView,
    turns: u8,
) -> &'a [Arrival] {
    let Some(u) = state.units().get(unit) else {
        return &[];
    };
    with_runtime(rt, |rt, nav, paths| match turns {
        1 => run::<true>(
            r,
            state,
            rt,
            nav,
            paths,
            u,
            view,
            Target::Reach(1),
            usize::MAX,
            None,
        ),
        2 => run::<false>(
            r,
            state,
            rt,
            nav,
            paths,
            u,
            view,
            Target::Reach(2),
            usize::MAX,
            None,
        ),
        _ => false,
    })
    .unwrap_or_default()
}

pub fn reachable_plots(
    r: &CompiledRules,
    state: &GameState,
    rt: &mut SimRuntime,
    unit: UnitId,
) -> Vec<(PlotId, Mp)> {
    tactical_reach(r, state, rt, unit, NavView::Actual, 1)
        .iter()
        .map(|a| (a.plot, a.remaining))
        .collect()
}

/// Includes transit-only steps and turn boundaries for validated execution.
pub fn route<'a>(
    r: &CompiledRules,
    state: &GameState,
    rt: &'a mut SimRuntime,
    unit: UnitId,
    goal: PlotId,
    view: NavView,
    max_expansions: usize,
) -> Option<&'a [Arrival]> {
    let u = state.units().get(unit)?;
    with_runtime(rt, |rt, nav, paths| {
        run::<false>(
            r,
            state,
            rt,
            nav,
            paths,
            u,
            view,
            Target::Plot(goal),
            max_expansions,
            None,
        )
    })
}

pub fn find_path(
    r: &CompiledRules,
    state: &GameState,
    rt: &mut SimRuntime,
    unit: UnitId,
    goal: PlotId,
    discovered_only: bool,
    max_expansions: usize,
) -> Option<Vec<PlotId>> {
    let view = if discovered_only {
        NavView::Observed(state.units().get(unit)?.owner)
    } else {
        NavView::Actual
    };
    Some(
        route(r, state, rt, unit, goal, view, max_expansions)?
            .iter()
            .map(|a| a.plot)
            .collect(),
    )
}
