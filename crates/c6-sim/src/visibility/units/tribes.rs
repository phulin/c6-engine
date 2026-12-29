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
    let tribe = ch.tribe;
    // The tribe can assign its new scout before placement sight is
    // published. Standard 43, turn 54 reports a city from the spawn tile
    // even though the scout has no movement until the next activation.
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
        // Rewind later placements: a formation enters member by member.
        // Multiple units of one tribe contribute independently. Detection
        // isn't consulted for ViewUnit, even on a concealed unit's layer.
        let mut occupant = |id: UnitId, owner, plot, kind, membership| {
            if owner == src.owner {
                if plot == src.plot
                    && let Some(t) = membership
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
                occupant(id, u.owner, u.plot, u.kind, u.tribe);
            }
        }
        for (i, next) in future.iter().enumerate() {
            if next.id.is_some()
                && let Some(before) = next.before
                && !future[..i].iter().any(|c| c.id == next.id)
            {
                occupant(next.id, before.owner, before.plot, before.kind, next.tribe);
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
        }
        let Some(owner) = territory(s.board(), plot, future) else {
            continue;
        };
        if clans && let Some(id) = tribe {
            credits.push((id, owner));
        }
        if let Some(id) = scout {
            let district = future
                .iter()
                .find_map(|next| match next.projection {
                    Projection::District {
                        plot: p, before, ..
                    } if p == plot => Some(before.is_some()),
                    _ => None,
                })
                .unwrap_or_else(|| s.board().has_structure(plot) || s.city_at_plot(plot).is_some());
            // OnCitySpotted checks type, even for a pillaged site. A later
            // removal or construction cannot affect this reveal.
            if district
                || geometry::improvement_before(plot, future)
                    .unwrap_or_else(|| c6_state::delta::SightImprovement::read(s.board(), plot))
                    .present()
            {
                reports.observe(s, id, plot, owner);
            }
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
