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

impl Change {
    pub(super) fn visit(
        &self,
        src: Source,
        adding: bool,
        r: &CompiledRules,
        b: &Board,
        districts: &c6_core::EntityStore<c6_core::DistrictId, crate::state::District>,
        mut add: impl FnMut(usize, bool),
    ) {
        // Destruction withdraws the inner ring only. The distant
        // contribution becomes explicit retained detection.
        let destroyed =
            self.id.is_some() && self.after.is_none() && r.unit(src.kind).flags.detects_concealed;
        let mut add = |i, d| {
            add(
                i,
                d && (!destroyed || b.geometry().distance(src.plot, PlotId::from_index(i)) <= 1),
            )
        };
        if let Some(shared) = self.projection.recorded(adding) {
            for &(i, d) in shared {
                add(i, d);
            }
        } else {
            src.visit(r, b, districts, add);
        }
    }
}

pub(super) fn footprint(r: &CompiledRules, s: &GameState, donor: PlayerId) -> Box<[(usize, bool)]> {
    let mut counts = vec![SightCount::default(); s.board().plot_count()];
    let mut add = |i: usize, d: bool| {
        counts[i].visible += 1;
        counts[i].detected += u32::from(d);
    };
    geometry::direct(r, s, donor, &mut add);
    add_rings(s, s.players().get(donor).unwrap(), |i, d, _, _, _| {
        add(i, d)
    });
    counts
        .into_iter()
        .enumerate()
        .flat_map(|(i, c)| (0..c.visible).map(move |n| (i, n < c.detected)))
        .collect()
}
