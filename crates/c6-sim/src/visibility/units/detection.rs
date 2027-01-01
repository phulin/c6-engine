//! XP2 rebuilds combined detection from explicit layers when loading a
//! Civ save. A simulator checkpoint instead resumes the live counters.
use super::*;

/// Defeat can remove an entire donor from the roster in one rebuild.
/// As with individual withdrawals, any deficit beyond zero is spent.
pub(in crate::visibility) fn refresh_offsets(
    offsets: &mut Vec<(PlotId, i32)>,
    paths: &mut [SightCount],
    detection: &mut BitSet,
) {
    offsets.retain_mut(|(plot, offset)| {
        let i = plot.index();
        let count = &mut paths[i].detected;
        *offset = (*offset).max(-(*count as i32));
        *count = count
            .checked_add_signed(*offset)
            .expect("live detection overflow");
        if *count == 0 {
            detection.remove(i);
        } else {
            detection.insert(i);
        }
        *offset != 0
    });
}

/// Placement remembers which plots to withdraw. XP2 selects the hidden
/// layer again using the current water flag. On destruction, game effects
/// have already removed SeeHidden before Unit::Placement::Remove runs.
pub(super) fn withdraw(
    w: &mut WorldMut,
    old: &mut Footprint,
    new: Option<&Footprint>,
    viewers: BitMask64,
) {
    let src = old.source;
    let def = w.rules().unit(src.kind);
    let owner = src.owner;
    let offsets = &w.players().get(owner).unwrap().direct_detection_offsets;
    if !offsets.iter().any(|e| e.1 < 0) {
        if !def.flags.detects_concealed {
            return;
        }
        if let Coverage::Local(mask) = old.plots
            && new.is_some()
            && mask.detected
                == mask.visible & w.runtime().unit_sight.origins[src.plot.index()].detection(def)
        {
            return;
        }
    }
    if !matches!(old.plots, Coverage::List(_)) {
        old.plots = Coverage::List(old.expand(&w.runtime().unit_sight));
    }
    let Coverage::List(plots) = &mut old.plots else {
        unreachable!()
    };
    for (plot, detected) in plots {
        let plot = *plot;
        let debit =
            if def.flags.detects_concealed && w.board().geometry().distance(src.plot, plot) > 1 {
                new.is_some()
                    && match def.domain {
                        c6_rules::Domain::Land => !w.board().terrain(plot).is_water(),
                        c6_rules::Domain::Sea => w.board().terrain(plot).is_water(),
                        c6_rules::Domain::Air => false,
                    }
            } else {
                *detected
            };
        let mut delta = i32::from(*detected) - i32::from(debit);
        *detected = debit;
        if debit {
            let p = w.players().get(owner).unwrap();
            let offsets = &p.direct_detection_offsets;
            let prior = offsets
                .binary_search_by_key(&plot, |e| e.0)
                .map_or(0, |i| offsets[i].1);
            if prior + delta < 0 {
                // Only a terrain conversion can debit another source's
                // detection. The direct and combined counts clip independently.
                let remaining = w
                    .runtime()
                    .unit_sight
                    .for_player(p)
                    .map(|(_, f)| f)
                    .chain(new)
                    .filter(|f| {
                        let mut found = false;
                        f.visit(&w.runtime().unit_sight, |p, d| found |= d && p == plot);
                        found
                    })
                    .count() as i32;
                if remaining + prior + delta < 0 {
                    delta += 1;
                    for i in viewers.iter_ones() {
                        w.offset_combined_detection(PlayerId::from_index(i), plot, -1);
                    }
                }
            }
        }
        if delta != 0 {
            w.offset_direct_detection(owner, plot, delta);
        }
    }
}
