//! Water crossings and engineer-built mountain passages.
use super::{MoveError, StepPlan};
use crate::state::GameState;
use c6_core::{BitSet, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{DistrictRole, Terrain};

/// Coastal centers include one-tile lakes. Completing a Canal or Panama
/// also marks every adjacent city navigable, regardless of ownership.
/// Pillage closes the district itself without clearing the city's domain.
pub(crate) fn dual_domain(state: &GameState, plot: PlotId) -> bool {
    let b = state.board();
    (state.city_at_plot(plot).is_some() && b.center_sea_access(plot))
        || canal(state, plot)
        || bridge(state, plot)
}

#[inline]
pub fn bridge(state: &GameState, plot: PlotId) -> bool {
    let rules = state.rules();
    state
        .board()
        .operating_wonder(plot)
        .is_some_and(|k| rules.wonder(k).bridge)
}

#[inline]
pub fn canal(state: &GameState, plot: PlotId) -> bool {
    let rules = state.rules();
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
    state: &GameState,
    actor: PlayerId,
    engineer: UnitId,
    plot: PlotId,
) -> bool {
    let rules = state.rules();
    rules
        .available_improvements()
        .find(|d| d.tunnel)
        .is_some_and(|d| can_build_adjacent(state, actor, engineer, plot, d.kind))
}

pub fn can_build_adjacent(
    state: &GameState,
    actor: PlayerId,
    builder: UnitId,
    plot: PlotId,
    kind: c6_core::ImprovementKind,
) -> bool {
    let rules = state.rules();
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
        && crate::economy::construction::improvement_site(state, actor, plot, kind).is_ok()
}

// Entrances can share a mountain or belong to one contiguous mountain range.
// Search is only needed on an explicit crossing, never for ordinary map steps.
pub(super) fn connected(state: &GameState, from: PlotId, to: PlotId) -> bool {
    let rules = state.rules();
    let b = state.board();
    let g = b.geometry();
    if to.index() >= b.plot_count()
        || from == to
        || g.is_adjacent(from, to)
        || !b.is_passable_land(from)
        || !b.is_passable_land(to)
    {
        return false;
    }
    // AddMountainPortal attaches land plots to each shared mountain
    // area. Border rules apply at the exit, not on the mountain itself.
    let entrance = |p| {
        b.improvement(p)
            .is_some_and(|k| rules.improvement(k).tunnel)
            && !b.is_improvement_pillaged(p)
    };
    use super::portal_area::{self, Terrain as Part};
    let mut open = Vec::new();
    let mut entrances = Vec::new();
    let mut seen = BitSet::new(b.plot_count());
    for start in g
        .neighbors_raw(from)
        .into_iter()
        .filter_map(PlotId::into_option)
        .filter(|&p| entrance(p))
    {
        portal_area::exits(g, start, &mut seen, &mut open, &mut entrances, |p| {
            if b.terrain(p).is_water() {
                Part::Other
            } else if !b.is_passable_land(p) {
                Part::Barrier {
                    mountain: b.terrain(p) == Terrain::Mountain,
                    tunnel: entrance(p),
                }
            } else {
                Part::Entrance
            }
        });
        if entrances.contains(&to) {
            return true;
        }
    }

    false
}

pub fn crossing(
    state: &crate::state::GameState,
    actor: PlayerId,
    unit: UnitId,
    to: PlotId,
) -> Result<StepPlan, MoveError> {
    let u = state.units().get(unit).ok_or(MoveError::UnknownUnit)?;
    if u.owner != actor {
        return Err(MoveError::NotOwned);
    }
    // A projected MoveTo can discover an exit by crossing (Windows 53, 1568064).
    if to.index() >= state.board().plot_count()
        || !state
            .players()
            .get(actor)
            .is_some_and(|p| p.discovered.contains(to.index()))
    {
        return Err(MoveError::Impassable);
    }
    let cursor = super::Cursor::new(state, *u)?;
    super::prepare_from(state, &cursor, to, false, true)
}
