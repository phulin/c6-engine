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

pub(super) fn link(
    r: &CompiledRules,
    s: &GameState,
    d: Delta,
) -> Option<(PlayerId, PlayerId, bool)> {
    match d {
        Delta::SharedSightChanged {
            donor,
            viewer,
            added,
        } => Some((donor, viewer, added)),
        Delta::AllianceSightChanged {
            donor,
            viewer,
            before,
            after,
            ..
        } => {
            let enabled = || alliance_trait(r, s, donor, viewer);
            let added = after.resolve(enabled);
            (added != before.resolve(enabled)).then_some((donor, viewer, added))
        }
        _ => None,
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
        if let Some((donor, viewer, added)) = link(r, s, d)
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
    let mut add = |i: usize, d: bool| {
        counts[i].visible += 1;
        counts[i].detected += u32::from(d);
    };
    geometry::at_step(r, s, log, donor, future, &mut add);
    add_rings(s, s.players().get(donor).unwrap(), |i, d, _, _, _| {
        add(i, d)
    });
    for &d in future.iter().rev() {
        if let Delta::PlotSightChanged { plot, owner, added } = d
            && owner == donor
        {
            Source::ring(owner, plot).visit(r, s.board(), s.districts(), |i, _| {
                if added {
                    counts[i].visible -= 1;
                } else {
                    counts[i].visible += 1;
                }
            });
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
    index: usize,
    detached: &[(usize, PlayerId, PlotId)],
) -> Change {
    let entries = log.pending_sight();
    let blocker = matches!(
        entries[index],
        Delta::AllianceSightChanged { blocker: true, .. }
    );
    let mut retained = s.players().get(donor).unwrap().retained_detection.clone();
    for &(step, owner, target) in detached {
        if step < index && owner == donor {
            retained.push((target, 1));
        }
    }
    let mask = BitMask64::bit(viewer.index());
    let source = Source::ring(donor, PlotId::NONE);
    Change {
        id: UnitId::NONE,
        tribe: None,
        scout: false,
        claim: None,
        projection: Projection::Shared {
            plots: footprint(r, s, log, donor, &entries[index + 1..]),
            retained,
            blocker,
        },
        before: (!added).then_some(source),
        after: added.then_some(source),
        from: mask,
        to: mask,
    }
}
