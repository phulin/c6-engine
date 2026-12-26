//! Water crossings and engineer-built mountain passages.
use super::{MoveError, StepPlan, can_enter_territory, is_in_enemy_zoc};
use crate::SimRuntime;
use c6_core::{BitSet, EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, DistrictRole, Domain, Terrain};
use c6_state::GameState;

#[inline]
pub fn bridge(rules: &CompiledRules, state: &GameState, plot: PlotId) -> bool {
    state
        .board()
        .wonder(plot)
        .is_some_and(|k| rules.wonder(k).bridge)
}

#[inline]
pub fn canal(rules: &CompiledRules, state: &GameState, plot: PlotId) -> bool {
    state
        .board()
        .district(plot)
        .and_then(|id| state.districts().get(id))
        .is_some_and(|d| {
            d.completed && !d.pillaged && rules.district(d.kind).role == DistrictRole::Canal
        })
        || state
            .board()
            .wonder(plot)
            .is_some_and(|k| rules.wonder(k).canal)
}

#[inline]
pub fn improvement_zoc(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    plot: PlotId,
    adjacent: bool,
) -> bool {
    let b = state.board();
    let Some(k) = b.improvement(plot) else {
        return false;
    };
    let def = rules.improvement(k);
    (if adjacent {
        def.adjacent_zoc
    } else {
        def.tile_zoc
    }) && !b.is_improvement_pillaged(plot)
        && b.owner(plot)
            .is_some_and(|owner| state.is_at_war(actor, owner))
}

pub fn can_build_tunnel(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    engineer: UnitId,
    plot: PlotId,
) -> bool {
    let Some(u) = state.units().get(engineer) else {
        return false;
    };
    let b = state.board();
    u.owner == actor
        && rules.unit(u.kind).flags.engineer
        && u.charges > 0
        && !u.movement.is_zero()
        && plot.index() < b.plot_count()
        && b.geometry().is_adjacent(u.plot, plot)
        && b.owner(plot) == Some(actor)
        && !state.in_park(plot)
        && b.terrain(plot) == Terrain::Mountain
        && b.natural_wonder(plot).is_none()
        && b.improvement(plot).is_none()
        && b.district(plot).is_none()
        && b.wonder(plot).is_none()
        && rules
            .improvements
            .iter()
            .find(|d| d.tunnel)
            .is_some_and(|d| {
                d.prereq_tech
                    .is_none_or(|tech| state.players().get(actor).is_some_and(|p| p.has_tech(tech)))
            })
}

// Entrances can share a mountain or belong to one contiguous mountain range.
// Search is only needed on an explicit crossing, never for ordinary map steps.
fn connected(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    from: PlotId,
    to: PlotId,
) -> bool {
    let b = state.board();
    let g = b.geometry();
    let entrance = |p| {
        b.improvement(p)
            .is_some_and(|k| rules.improvement(k).tunnel)
            && !b.is_improvement_pillaged(p)
            && can_enter_territory(state, actor, b.owner(p))
    };
    let mut open: Vec<_> = g
        .neighbors_raw(from)
        .into_iter()
        .filter_map(PlotId::into_option)
        .filter(|&p| entrance(p))
        .collect();
    if open.is_empty() {
        return false;
    }
    let mut seen = BitSet::new(b.plot_count());
    while let Some(p) = open.pop() {
        if !seen.insert(p.index()) {
            continue;
        }
        if entrance(p) && g.is_adjacent(p, to) {
            return true;
        }
        open.extend(
            g.neighbors_raw(p)
                .into_iter()
                .filter_map(PlotId::into_option)
                .filter(|&n| b.terrain(n) == Terrain::Mountain && !seen.contains(n.index())),
        );
    }
    false
}

pub fn crossing(
    rules: &CompiledRules,
    state: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    unit: UnitId,
    to: PlotId,
) -> Result<StepPlan, MoveError> {
    let u = state.units().get(unit).ok_or(MoveError::UnknownUnit)?;
    if u.owner != actor {
        return Err(MoveError::NotOwned);
    }
    crossing_from(rules, state, rt, u, to)
}

pub(crate) fn crossing_from(
    rules: &CompiledRules,
    state: &GameState,
    rt: &SimRuntime,
    u: &c6_state::Unit,
    to: PlotId,
) -> Result<StepPlan, MoveError> {
    let actor = u.owner;
    let unit = u.id;
    let b = state.board();
    if to.index() >= b.plot_count()
        || to == u.plot
        || !b.is_passable_land(to)
        || !state
            .players()
            .get(actor)
            .unwrap()
            .discovered
            .contains(to.index())
        || !can_enter_territory(state, actor, b.owner(to))
        || !connected(rules, state, actor, u.plot, to)
    {
        return Err(MoveError::Impassable);
    }
    let cost = MovementPoints::from_whole(2) + u.exit_cost;
    let mut zoc = false;
    for id in [Some(unit), u.escort].into_iter().flatten() {
        let member = state.units().get(id).ok_or(MoveError::UnknownUnit)?;
        let def = rules.unit(member.kind);
        if def.domain != Domain::Land || u.embarked {
            return Err(MoveError::Impassable);
        }
        if u.movement < cost || member.movement < cost {
            return Err(MoveError::InsufficientMovement);
        }
        if state
            .city_at_plot(to)
            .is_some_and(|(_, c)| state.is_at_war(actor, c.owner))
            || rt
                .units_at(to)
                .filter_map(|i| state.units().get(i))
                .any(|other| {
                    state.is_at_war(actor, other.owner)
                        || rules.unit(other.kind).formation == def.formation
                })
        {
            return Err(MoveError::BlockedByEnemy);
        }
        zoc |= is_in_enemy_zoc(rules, state, rt, id, to, false);
    }
    Ok(StepPlan {
        unit,
        from: u.plot,
        to,
        cost,
        exit_cost: MovementPoints::ZERO,
        triggers_zoc: zoc,
        next_embarked: false,
    })
}
