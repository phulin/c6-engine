//! Religious healing is local and follows religion, even across borders.
use crate::SimRuntime;
use crate::WorldMut;
use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, training::Training};
use crate::state::{GameState, Unit};

pub(crate) fn targets(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    id: UnitId,
) -> Result<Vec<UnitId>, &'static str> {
    let u = s.units().get(id).ok_or("unknown healer")?;
    let def = r.unit(u.kind);
    if u.owner != actor || def.religious_heal <= 0 || u.charges == 0 || u.movement.is_zero() {
        return Err("unit cannot use religious healing");
    }
    // GetHealTargets visits the current layer first and then each
    // adjacent plot in direction order, preserving arrival order per plot.
    let targets: Vec<_> = std::iter::once(u.plot)
        .chain(
            s.board()
                .geometry()
                .neighbors_raw(u.plot)
                .into_iter()
                .filter_map(PlotId::into_option),
        )
        .flat_map(|p| rt.units_at(p))
        .filter(|&target| {
            s.units().get(target).is_some_and(|t| {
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

pub(crate) fn heal(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, targets: Vec<UnitId>) {
    let healer = w.state().units().get(id).unwrap();
    let amount = r.unit(healer.kind).religious_heal;
    for t in targets {
        w.edit_unit(t, |u| u.hp = (u.hp + amount).min(Unit::MAX_HP));
    }
    super::spend_charges(w, id, 1);
}

// Each owner Guru grants the aura. Once granted, a nearby friendly
// Guru satisfies its local requirement, including the recipient itself.
pub(crate) fn sources<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    u: &Unit,
) -> impl Iterator<Item = Option<PlotId>> + 'a {
    let (owner, id, escort) = (u.owner, u.id, u.escort);
    let enabled = r.unit(u.kind).religious_strength > 0;
    let healer = move |unit: &Unit| r.unit(unit.kind).religious_heal > 0;
    let active = enabled
        && s.players().get(owner).is_some_and(|p| {
            p.units
                .iter()
                .any(|&i| s.unit_grants(i).training.has(Training::GuruGuidance))
        });
    active
        .then_some(s)
        .into_iter()
        .flat_map(|s| s.units().iter())
        .filter_map(move |(_, other)| {
            if !healer(other)
                || !(owner == other.owner
                    || s.living_allies(owner).any(|(ally, _)| ally == other.owner)
                    || s.suzerain(other.owner) == Some(owner))
            {
                return None;
            }
            let travels = other.id == id || (escort.is_some() && escort == other.escort);
            Some((!travels).then_some(other.plot))
        })
}
pub(crate) fn observed_sources<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    u: &Unit,
    observer: Option<PlayerId>,
) -> impl Iterator<Item = Option<PlotId>> + 'a {
    sources(r, s, u).filter(move |source| {
        source.is_none_or(|p| {
            observer.is_none_or(|id| {
                s.players()
                    .get(id)
                    .is_some_and(|player| player.visible.contains(p.index()))
            })
        })
    })
}
pub(crate) fn guided_in(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    plot: PlotId,
    observer: Option<PlayerId>,
) -> bool {
    observed_sources(r, s, u, observer)
        .any(|p| p.is_none_or(|p| s.board().geometry().distance(p, plot) <= 1))
}
