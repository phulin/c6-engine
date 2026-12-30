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
