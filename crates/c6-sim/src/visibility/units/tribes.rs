//! ViewPlotContents calls ViewUnit for each map layer before the sight
//! manager dispatches OnPlotRevealed for the unit adding sight.
use super::*;
use crate::world::barbarians::raids::Sightings;
use c6_core::TribeId;
use c6_state::PlayerKind;

pub(super) fn observe(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    ch: &Change,
    src: Source,
    future: &[Change],
    views: &contacts::Batch,
) {
    let s = w.state();
    if !s
        .players()
        .get(src.owner)
        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
        || views.revealed().next().is_none()
    {
        return;
    }
    let tribe = s.units().get(ch.id).and_then(|u| u.tribe);
    // CreateUnits places the new unit before CreateScouts sets UNITAI_EXPLORE.
    let scout = tribe.filter(|id| ch.before.is_some() && s.tribes()[id.index()].scout == ch.id);
    let clans = s.clan_claim_counter().is_some();
    if !clans && scout.is_none() {
        return;
    }
    let mut reports = Sightings::default();
    let mut observers = Vec::new();
    let mut foreign = Vec::new();
    if clans {
        // Rewind later placements: a formation enters member by member.
        // Multiple units of one tribe contribute independently. Detection
        // isn't consulted for ViewUnit, even on a concealed unit's layer.
        let mut occupant = |id: UnitId, owner, plot, kind| {
            if owner == src.owner {
                if plot == src.plot
                    && let Some(t) = s.units().get(id).and_then(|u| u.tribe)
                {
                    observers.push(t);
                }
            } else if views.revealed().any(|p| p == plot) {
                let layer = s.unit_layers().position(|l| l == r.unit(kind).layer_mask());
                foreign.push((layer, s.arrival_order(id), plot, owner));
            }
        };
        for (id, u) in s.units().iter() {
            if !future.iter().any(|c| c.id == id) {
                occupant(id, u.owner, u.plot, u.kind);
            }
        }
        for (i, next) in future.iter().enumerate() {
            if next.id.is_some()
                && let Some(before) = next.before
                && !future[..i].iter().any(|c| c.id == next.id)
            {
                occupant(next.id, before.owner, before.plot, before.kind);
            }
        }
        foreign.sort_unstable_by_key(|v| (v.0, v.1));
    }
    let mut credits: Vec<(TribeId, PlayerId)> = Vec::new();
    for plot in views.revealed() {
        if clans {
            for &(_, _, p, owner) in &foreign {
                if p == plot {
                    credits.extend(observers.iter().map(|&id| (id, owner)));
                }
            }
            if let Some(id) = tribe
                && let Some(owner) = territory(s.board(), plot, future)
            {
                credits.push((id, owner));
            }
        }
        if let Some(id) = scout {
            reports.observe(s, id, plot);
        }
    }
    // Preserve callback order for stable ties, with one delta per tribe.
    credits.sort_by_key(|v| v.0);
    for group in credits.chunk_by(|a, b| a.0 == b.0) {
        w.edit_tribe(group[0].0, |t| {
            for &(_, owner) in group {
                t.add_incite_target(owner);
            }
        });
    }
    if let Some(id) = scout {
        reports.apply(w, id);
    }
}
