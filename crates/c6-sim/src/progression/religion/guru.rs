//! Religious healing is local and follows religion, even across borders.
use crate::WorldMut;
use crate::state::{GameState, Unit};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};

pub(crate) fn targets(
    state: &crate::state::GameState,
    actor: PlayerId,
    id: UnitId,
) -> Result<Vec<UnitId>, &'static str> {
    let r = state.rules();

    let u = state.units().get(id).ok_or("unknown healer")?;
    let def = r.unit(u.kind);
    if u.owner != actor || def.religious_heal <= 0 || u.charges == 0 || u.movement.is_zero() {
        return Err("unit cannot use religious healing");
    }
    // GetHealTargets visits the current layer first and then each
    // adjacent plot in direction order, preserving arrival order per plot.
    let targets: Vec<_> = std::iter::once(u.plot)
        .chain(
            state
                .board()
                .geometry()
                .neighbors_raw(u.plot)
                .into_iter()
                .filter_map(PlotId::into_option),
        )
        .flat_map(|p| state.units_at(p))
        .filter(|&target| {
            state.units().get(target).is_some_and(|t| {
                let d = r.unit(t.kind);
                d.layer_mask() == def.layer_mask()
                    && d.religious_strength > 0
                    && t.religion == u.religion
                    && t.hp < Unit::MAX_HP
            })
        })
        .collect();
    if targets.is_empty() {
        Err("no wounded religious unit of the same religion in range")
    } else {
        Ok(targets)
    }
}

pub(crate) fn heal(w: &mut WorldMut<'_>, id: UnitId, targets: Vec<UnitId>) {
    let healer = w.state().units().get(id).unwrap();
    let amount = w.rules().unit(healer.kind).religious_heal;
    for t in targets {
        w.heal_unit(t, amount);
    }
    super::spend_charges(w, id, 1);
}

pub(crate) fn friendly(s: &GameState, owner: PlayerId, guru: PlayerId) -> bool {
    owner == guru
        || s.living_allies(owner).any(|(ally, _)| ally == guru)
        || s.suzerain(guru) == Some(owner)
}

// Each owner Guru grants the aura. Once granted, a nearby friendly
// Guru satisfies its local requirement, including the recipient itself.
pub(crate) fn sources<'a>(s: &'a GameState, u: &Unit) -> impl Iterator<Item = Option<PlotId>> + 'a {
    let r = s.rules();
    let (owner, id, escort) = (u.owner, u.id, u.escort);
    let enabled = r.unit(u.kind).religious_strength > 0;
    let healer = move |unit: &Unit| r.unit(unit.kind).religious_heal > 0;
    let active = enabled
        && s.derived()
            .guidance
            .get(owner.index())
            .is_some_and(|&count| count > 0);
    active
        .then_some(s)
        .into_iter()
        .flat_map(|s| s.units().iter())
        .filter_map(move |(_, other)| {
            if !healer(other) || !friendly(s, owner, other.owner) {
                return None;
            }
            let travels = other.id == id || (escort.is_some() && escort == other.escort);
            Some((!travels).then_some(other.plot))
        })
}
pub(crate) fn observed_sources<'a>(
    s: &'a GameState,
    u: &Unit,
    observer: Option<PlayerId>,
) -> impl Iterator<Item = Option<PlotId>> + 'a {
    sources(s, u).filter(move |source| {
        source.is_none_or(|p| {
            observer.is_none_or(|id| {
                s.players()
                    .get(id)
                    .is_some_and(|player| player.visible.contains(p.index()))
            })
        })
    })
}
pub(crate) fn guided_in(s: &GameState, u: &Unit, plot: PlotId, observer: Option<PlayerId>) -> bool {
    (plot == u.plot && s.unit_grants(u.id).retained_guidance)
        || observed_sources(s, u, observer)
            .any(|p| p.is_none_or(|p| s.board().geometry().distance(p, plot) <= 1))
}
