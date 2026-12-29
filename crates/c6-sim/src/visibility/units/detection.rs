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

pub(super) fn change(
    paths: &mut [SightCount],
    detection: &mut BitSet,
    offsets: &mut Vec<(PlotId, i32)>,
    i: usize,
    amount: u32,
    added: bool,
    blocker: bool,
) {
    let count = &mut paths[i].detected;
    let correction = if blocker {
        // Suspending or resuming a grant only changes ordinary sight.
        // Offset the change in the direct donor sum for future rebuilds.
        if added {
            -(amount as i32)
        } else {
            amount as i32
        }
    } else if added {
        *count += amount;
        detection.insert(i);
        return;
    } else {
        // Both unit withdrawals and grant removals clamp at zero. A
        // decrement against a missing contribution consumes the deficit.
        let missing = amount.saturating_sub(*count);
        *count = count.saturating_sub(amount);
        if *count == 0 {
            detection.remove(i);
        }
        missing as i32
    };
    if correction == 0 {
        return;
    }
    match offsets.binary_search_by_key(&i, |e| e.0.index()) {
        Ok(j) => {
            offsets[j].1 += correction;
            if offsets[j].1 == 0 {
                offsets.remove(j);
            }
        }
        Err(j) => offsets.insert(j, (PlotId::from_index(i), correction)),
    }
}
