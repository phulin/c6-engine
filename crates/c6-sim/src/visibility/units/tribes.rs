//! ViewPlotContents calls ViewUnit for each map layer before the sight
//! manager dispatches OnPlotRevealed for the unit adding sight.
use super::*;
use crate::state::PlayerKind;
use crate::world::barbarians::raids::Sightings;
use c6_core::TribeId;

pub(super) fn observe(
    w: &mut WorldMut<'_>,
    ch: &Change,
    unit: c6_core::UnitId,
    src: Source,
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
    let tribe = ch.tribe;
    // The scout role is known at placement. In Standard 43, turn 54, a scout
    // reports a city from its spawn tile before it can move.
    let scout = tribe
        .filter(|id| ch.scout || (ch.before.is_none() && s.tribes()[id.index()].scout == unit));
    let clans = s.clan_claim_counter().is_some();
    if !clans && scout.is_none() {
        return;
    }
    let mut reports = Sightings::default();
    let mut observers = Vec::new();
    if clans {
        for id in s.units_at(src.plot) {
            let u = s.units().get(id).unwrap();
            if u.owner == src.owner
                && let Some(tribe) = u.tribe
            {
                observers.push(tribe);
            }
        }
    }
    let mut foreign = Vec::new();
    let mut credits: Vec<(TribeId, PlayerId)> = Vec::new();
    for plot in views.revealed() {
        if !observers.is_empty() {
            foreign.clear();
            for id in s.units_at(plot) {
                let u = s.units().get(id).unwrap();
                if u.owner != src.owner {
                    let layer = s
                        .unit_layers()
                        .position(|l| l == w.rules().unit(u.kind).layer_mask());
                    foreign.push((layer, s.arrival_order(id), u.owner));
                }
            }
            foreign.sort_unstable_by_key(|v| (v.0, v.1));
            for &(_, _, owner) in &foreign {
                credits.extend(observers.iter().map(|&id| (id, owner)));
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
        for &(_, owner) in group {
            w.add_tribe_incite_target(group[0].0, owner);
        }
    }
    if let Some(id) = scout {
        reports.apply(w, id);
    }
}
