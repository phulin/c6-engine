//! Single generic pathfinder & reachability engine backed by `SimRuntime::scratch`.
//! Generation-stamped arrays give O(1) reset between searches with zero heap
//! allocations and zero `thread_local!` state.

use crate::movement::evaluate_step;
use crate::runtime::SimRuntime;
use c6_core::{EntityId, MovementPoints, PlotId, UnitId};
use c6_rules::CompiledRules;
use c6_state::GameState;
use std::cmp::Reverse;

/// Computes all plots reachable by `unit_id` within its remaining movement this turn.
/// Returns `(plot, remaining_mp_after_arrival)` excluding the unit's starting plot.
pub fn reachable_plots(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &mut SimRuntime,
    unit_id: UnitId,
) -> Vec<(PlotId, MovementPoints)> {
    let Some(unit) = state.units().get(unit_id) else {
        return Vec::new();
    };
    if unit.movement.is_zero() {
        return Vec::new();
    }
    let plot_count = state.board().plot_count();
    let max_quarters = unit.movement.quarters();
    let unmoved_allowance = if !unit.has_moved {
        unit.movement_start
    } else {
        MovementPoints::from_quarters(u32::MAX)
    };
    let start = unit.plot;
    let start_embarked = unit.embarked;
    let def = rules.unit(unit.kind);

    let stamp = runtime.scratch.reset_search(plot_count);
    runtime.scratch.stamp[start.index()] = stamp;
    runtime.scratch.g_cost[start.index()] = 0;
    runtime.scratch.heap.push(Reverse((0, 0, start)));

    let mut out = Vec::with_capacity(16);

    while let Some(Reverse((spent, _, cur))) = runtime.scratch.heap.pop() {
        if spent > runtime.scratch.g_cost[cur.index()] {
            continue;
        }
        let rem = MovementPoints::from_quarters(max_quarters.saturating_sub(spent));
        if cur != start {
            // Only emit plots where the unit can legally end (no friendly formation stack).
            let conflict = crate::movement::has_friendly_formation_conflict(
                rules,
                state,
                runtime,
                unit.owner,
                def.formation,
                cur,
                Some(unit_id),
            );
            if !conflict {
                out.push((cur, rem));
            }
        }
        if rem.is_zero() {
            continue;
        }
        let cur_embarked = if cur == start {
            start_embarked
        } else {
            state.board().terrain(cur).is_water() && def.domain == c6_rules::Domain::Land
        };
        let neighbors = state.board().geometry().neighbors_raw(cur);
        for n in neighbors {
            let Some(next) = n.into_option() else {
                continue;
            };
            let Ok(step) = evaluate_step(
                rules,
                state,
                runtime,
                unit_id,
                cur,
                next,
                cur_embarked,
                true,
            ) else {
                continue;
            };
            let allowed = if cur == start {
                rem.can_enter(step.cost, unmoved_allowance)
            } else {
                step.cost <= rem
            };
            if !allowed {
                continue;
            }
            let next_spent = if step.triggers_zoc || step.cost >= rem {
                max_quarters
            } else {
                spent + step.cost.quarters()
            };
            let ni = next.index();
            if runtime.scratch.stamp[ni] != stamp || next_spent < runtime.scratch.g_cost[ni] {
                runtime.scratch.stamp[ni] = stamp;
                runtime.scratch.g_cost[ni] = next_spent;
                runtime.scratch.parent[ni] = cur;
                runtime.scratch.heap.push(Reverse((next_spent, 0, next)));
            }
        }
    }
    out
}

/// Multi-turn A* shortest path from `unit_id`'s current plot to `goal`.
/// Respects fog-of-war discovery if `discovered_only` is true.
/// Returns the ordered sequence of plots to step onto (excluding start, including goal).
pub fn find_path(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &mut SimRuntime,
    unit_id: UnitId,
    goal: PlotId,
    discovered_only: bool,
    max_expansions: usize,
) -> Option<Vec<PlotId>> {
    let unit = state.units().get(unit_id)?;
    let start = unit.plot;
    if start == goal {
        return Some(Vec::new());
    }
    let player = state.players().get(unit.owner)?;
    if discovered_only && !player.discovered.contains(goal.index()) {
        return None;
    }
    let def = rules.unit(unit.kind);
    let board = state.board();
    let geom = board.geometry();
    let plot_count = board.plot_count();

    let stamp = runtime.scratch.reset_search(plot_count);
    runtime.scratch.stamp[start.index()] = stamp;
    runtime.scratch.g_cost[start.index()] = 0;
    runtime.scratch.parent[start.index()] = PlotId::NONE;
    let h0 = geom.distance(start, goal) * 4;
    runtime.scratch.heap.push(Reverse((h0, 0, start)));

    let mut expanded = 0usize;
    while let Some(Reverse((_, g, cur))) = runtime.scratch.heap.pop() {
        if g > runtime.scratch.g_cost[cur.index()] {
            continue;
        }
        if cur == goal {
            let mut path = Vec::new();
            let mut node = goal;
            while node != start && node.is_some() {
                path.push(node);
                node = runtime.scratch.parent[node.index()];
            }
            path.reverse();
            return Some(path);
        }
        expanded += 1;
        if expanded >= max_expansions {
            return None;
        }
        let cur_embarked = if cur == start {
            unit.embarked
        } else {
            board.terrain(cur).is_water() && def.domain == c6_rules::Domain::Land
        };
        for n in geom.neighbors_raw(cur) {
            let Some(next) = n.into_option() else {
                continue;
            };
            if discovered_only && !player.discovered.contains(next.index()) {
                continue;
            }
            let allow_pass_through = next != goal;
            let Ok(step) = evaluate_step(
                rules,
                state,
                runtime,
                unit_id,
                cur,
                next,
                cur_embarked,
                allow_pass_through,
            ) else {
                continue;
            };
            let ng = g.saturating_add(step.cost.quarters());
            let ni = next.index();
            if runtime.scratch.stamp[ni] != stamp || ng < runtime.scratch.g_cost[ni] {
                runtime.scratch.stamp[ni] = stamp;
                runtime.scratch.g_cost[ni] = ng;
                runtime.scratch.parent[ni] = cur;
                let f = ng.saturating_add(geom.distance(next, goal) * 4);
                runtime.scratch.heap.push(Reverse((f, ng, next)));
            }
        }
    }
    None
}
