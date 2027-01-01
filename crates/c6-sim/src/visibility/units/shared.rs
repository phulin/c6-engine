//! XP2 grants a donor's explicit visibility counts in plot order. A new
//! patron receives the sources present at that step, including levies that
//! have just returned. Subsequent placements flow through the new link.
use super::*;

impl Source {
    pub(super) fn ring(owner: PlayerId, plot: PlotId) -> Self {
        Self {
            owner,
            plot,
            kind: UnitKind::NONE,
            range: 1,
            through: false,
        }
    }
}

pub(super) fn footprint(w: &WorldMut, player: &Player) -> Vec<(PlotId, bool)> {
    let s = w.state();
    let mut counts = vec![SightCount::default(); s.board().plot_count()];
    add_sources(
        s,
        player,
        &w.runtime().unit_sight,
        |i, d, _, _, _, copies| {
            counts[i].visible += copies;
            if d {
                counts[i].detected += copies;
            }
        },
    );
    for &(plot, offset) in &player.direct_detection_offsets {
        if offset < 0 {
            counts[plot.index()].detected =
                counts[plot.index()].detected.saturating_add_signed(offset);
        }
    }
    counts
        .into_iter()
        .enumerate()
        .flat_map(|(i, c)| (0..c.visible).map(move |n| (PlotId::from_index(i), n < c.detected)))
        .collect()
}
