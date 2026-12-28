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
        districts: &c6_core::EntityStore<c6_core::DistrictId, c6_state::District>,
        mut add: impl FnMut(usize, bool),
    ) {
        if let Some(shared) = self.projection.recorded(adding) {
            for &(i, d) in shared {
                add(i, d);
            }
        } else {
            src.visit(r, b, districts, add);
        }
    }
}

pub(super) fn viewers(
    r: &CompiledRules,
    s: &GameState,
    owner: PlayerId,
    future: &[Delta],
) -> BitMask64 {
    let mut viewers = recipients(r, s, BitMask64::bit(owner.index()));
    for &d in future.iter().rev() {
        if let Delta::SharedSightChanged {
            donor,
            viewer,
            added,
        } = d
            && donor == owner
        {
            if added {
                viewers.remove(viewer.index());
            } else {
                viewers.insert(viewer.index());
            }
        }
    }
    viewers
}

pub(super) fn footprint(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    donor: PlayerId,
    future: &[Delta],
) -> Box<[(usize, bool)]> {
    let mut counts = vec![SightCount::default(); s.board().plot_count()];
    add_sources(
        r,
        s,
        s.players().get(donor).unwrap(),
        None,
        future,
        |i, d, _, _, _| {
            counts[i].visible += 1;
            counts[i].detected += u32::from(d);
        },
    );
    let mut undo = |src: Source, added: bool| {
        src.visit_at(r, s.board(), s.districts(), future, |i, d| {
            if added {
                counts[i].visible -= 1;
                counts[i].detected -= u32::from(d);
            } else {
                counts[i].visible += 1;
                counts[i].detected += u32::from(d);
            }
        })
    };
    let source = |id, plot| placement_source(r, s, log, id, donor, plot);
    for &d in future.iter().rev() {
        match d {
            Delta::UnitMoved {
                id,
                owner,
                from,
                to,
            } if owner == donor => {
                undo(source(id, to), true);
                undo(source(id, from), false);
            }
            Delta::UnitSpawned { id, owner, plot } if owner == donor => {
                undo(source(id, plot), true)
            }
            Delta::UnitRemoved { id, owner, plot } if owner == donor => {
                undo(source(id, plot), false)
            }
            Delta::PlotSightChanged { plot, owner, added } if owner == donor => {
                undo(Source::ring(owner, plot), added)
            }
            _ => {}
        }
    }
    counts
        .into_iter()
        .enumerate()
        .flat_map(|(i, c)| (0..c.visible).map(move |n| (i, n < c.detected)))
        .collect()
}

pub(super) fn transition(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    donor: PlayerId,
    viewer: PlayerId,
    added: bool,
    future: &[Delta],
) -> Change {
    let mask = BitMask64::bit(viewer.index());
    let source = Source::ring(donor, PlotId::NONE);
    Change {
        id: UnitId::NONE,
        claim: None,
        projection: Projection::Shared(footprint(r, s, log, donor, future)),
        before: (!added).then_some(source),
        after: added.then_some(source),
        from: mask,
        to: mask,
    }
}
