//! ViewPlotContents calls ViewUnit for each map layer before the sight
//! manager dispatches OnPlotRevealed for the unit adding sight.
use super::*;
use crate::state::PlayerKind;
use crate::world::barbarians::raids::Sightings;
use c6_core::TribeId;

pub(super) fn observe(w: &mut WorldMut<'_>, ch: &Change, src: Source, views: &contacts::Batch) {
    let s = w.state();
    if !s
        .players()
        .get(src.owner)
        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
        || views.revealed().next().is_none()
    {
        return;
    }
    let tribe = ch.tribe;
    // The scout role is known at placement. In Standard 43, turn 54, a scout
    // reports a city from its spawn tile before it can move.
    let scout = tribe
        .filter(|id| ch.scout || (ch.before.is_none() && s.tribes()[id.index()].scout == ch.id));
    let clans = s.clan_claim_counter().is_some();
    if !clans && scout.is_none() {
        return;
    }
    let mut reports = Sightings::default();
    let mut observers = Vec::new();
    let mut foreign = Vec::new();
    if clans {
        let mut occupant = |id: UnitId, owner, plot, kind, membership| {
            if owner == src.owner {
                if plot == src.plot
                    && let Some(t) = membership
                {
                    observers.push(t);
                }
            } else if views.revealed().any(|p| p == plot) {
                let layer = s
                    .unit_layers()
                    .position(|l| l == w.rules().unit(kind).layer_mask());
                foreign.push((layer, s.arrival_order(id), plot, owner));
            }
        };
        for (id, u) in s.units().iter() {
            occupant(id, u.owner, u.plot, u.kind, u.tribe);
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
        }
        let Some(owner) = s.board().owner(plot) else {
            continue;
        };
        if clans && let Some(id) = tribe {
            credits.push((id, owner));
        }
        if let Some(id) = scout {
            if s.board().has_structure(plot)
                || s.city_at_plot(plot).is_some()
                || crate::state::reports::SightImprovement::read(s.board(), plot).present()
            {
                reports.observe(s, id, plot, owner);
            }
        }
    }
    // Preserve callback order for stable ties, with one edit per tribe.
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
