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
        w.rules(),
        s,
        player,
        &w.runtime().unit_sight,
        |i, d, _, _, _| {
            counts[i].visible += 1;
            counts[i].detected += u32::from(d);
        },
    );
    counts
        .into_iter()
        .enumerate()
        .flat_map(|(i, c)| (0..c.visible).map(move |n| (PlotId::from_index(i), n < c.detected)))
        .collect()
}
