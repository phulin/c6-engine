//! Water crossings and engineer-built mountain passages.
use super::{MoveError, StepPlan, borders, is_in_enemy_zoc};
use crate::SimRuntime;
use c6_core::{BitSet, EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, DistrictRole, Domain, Terrain};
use c6_state::GameState;

/// Coastal city centers admit both domains even on a one-tile lake.
pub(crate) fn dual_domain(rules: &CompiledRules, state: &GameState, plot: PlotId) -> bool {
    let b = state.board();
    (state.city_at_plot(plot).is_some()
        && b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(|n| b.terrain(n).is_water()))
        || canal(rules, state, plot)
        || bridge(rules, state, plot)
}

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

pub fn can_build_tunnel(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    engineer: UnitId,
    plot: PlotId,
) -> bool {
    rules
        .improvements
        .iter()
        .find(|d| d.tunnel)
        .is_some_and(|d| can_build_adjacent(rules, state, actor, engineer, plot, d.kind))
}

pub fn can_build_adjacent(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    builder: UnitId,
    plot: PlotId,
    kind: c6_core::ImprovementKind,
) -> bool {
    let Some(d) = rules
        .improvements
        .get(kind.index())
        .filter(|d| d.adjacent_build)
    else {
        return false;
    };
    let Some(u) = state.units().get(builder) else {
        return false;
    };
    let b = state.board();
    let flags = &rules.unit(u.kind).flags;
    let capable = if d.engineer_only {
        flags.engineer
    } else {
        flags.can_improve
    };
    u.owner == actor
        && capable
        && u.charges > 0
        && !u.movement.is_zero()
        && plot.index() < b.plot_count()
        && b.geometry().is_adjacent(u.plot, plot)
        && b.terrain(u.plot).is_water() == b.terrain(plot).is_water()
        && crate::economy::construction::workable_origin(state, u.plot)
        && crate::economy::construction::improvement_site(rules, state, actor, plot, kind).is_ok()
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
            && borders::can_enter(rules, state, actor, b.owner(p))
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
    crossing_from(
        rules,
        state,
        rt,
        &super::formation_cursor(rules, state, *u)?,
        to,
    )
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
        || !borders::can_enter(rules, state, actor, b.owner(to))
        || !connected(rules, state, actor, u.plot, to)
    {
        return Err(MoveError::Impassable);
    }
    let cost = MovementPoints::from_whole(2) + u.exit_cost;
    let mut zoc = false;
    for id in state.escort_group(unit).members() {
        let member = state.units().get(id).ok_or(MoveError::UnknownUnit)?;
        let def = rules.unit(member.kind);
        if def.domain != Domain::Land || u.embarked {
            return Err(MoveError::Impassable);
        }
        if u.movement < cost {
            return Err(MoveError::InsufficientMovement);
        }
        if super::profile::Member::resolve(rules, state, member)?.tunnel_blocked(
            super::zoc::Site::live(rules, state, to)
                .guarded(actor, |host| state.is_at_war(actor, host)),
            b.owner(to),
        ) || rt
            .units_at(to)
            .filter_map(|i| state.units().get(i))
            .any(|other| {
                let occupant = rules.unit(other.kind);
                (state.is_at_war(actor, other.owner) && occupant.layer_mask() == def.layer_mask())
                    || occupant.stack_bit() == def.stack_bit()
            })
        {
            return Err(MoveError::BlockedByEnemy);
        }
        zoc |= is_in_enemy_zoc(rules, state, rt, id, to, false);
    }
    Ok(StepPlan {
        parked: false,
        unit,
        from: u.plot,
        to,
        cost,
        exit_cost: MovementPoints::ZERO,
        triggers_zoc: zoc,
        next_embarked: false,
    })
}
