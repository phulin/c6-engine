//! During replay the next edit to a plot supplies its current height.
//! Project only the sources in reach of an edit. Rewind must remove
//! exactly the footprints that forward publication will add.
use super::*;
use c6_state::delta::SightTerrain;

pub(crate) fn terrain_at(b: &Board, plot: PlotId, future: &[Delta]) -> SightTerrain {
    future
        .iter()
        .find_map(|d| match *d {
            Delta::SightGeometryChanged { plot: p, before } if p == plot => Some(before),
            _ => None,
        })
        .unwrap_or_else(|| SightTerrain::read(b, plot))
}

pub(super) fn remembered(m: &mut RememberedPlot, t: SightTerrain) {
    m.terrain = t.terrain;
    m.hills = t.hills;
    m.feature = t.feature;
}

pub(super) type Footprint = Box<[(usize, bool)]>;

#[derive(Clone, Debug, Default)]
pub(super) enum Projection {
    #[default]
    Live,
    Shared(Footprint),
    Historical {
        before: Footprint,
        after: Footprint,
        refresh: bool,
    },
    Terrain {
        plot: PlotId,
        before: SightTerrain,
        after: SightTerrain,
    },
}

impl Projection {
    pub(super) fn recorded(&self, adding: bool) -> Option<&[(usize, bool)]> {
        match self {
            Self::Historical { before, after, .. } => Some(if adding { after } else { before }),
            Self::Shared(plots) => Some(plots),
            _ => None,
        }
    }
}

fn footprint(r: &CompiledRules, s: &GameState, src: Option<Source>, future: &[Delta]) -> Footprint {
    let mut entries = Vec::new();
    if let Some(src) = src {
        src.visit_at(r, s.board(), s.districts(), future, |i, d| {
            entries.push((i, d))
        });
    }
    entries.into_boxed_slice()
}

pub(super) fn placement(
    r: &CompiledRules,
    s: &GameState,
    before: Option<Source>,
    after: Option<Source>,
    future: &[Delta],
) -> Projection {
    let affected = |plot| {
        [before, after].into_iter().flatten().any(|src| {
            src.kind.is_some() && s.board().geometry().distance(plot, src.plot) <= src.range
        })
    };
    if !future
        .iter()
        .any(|d| matches!(*d, Delta::SightGeometryChanged { plot, .. } if affected(plot)))
    {
        return Projection::Live;
    }
    Projection::Historical {
        before: footprint(r, s, before, future),
        after: footprint(r, s, after, future),
        refresh: false,
    }
}

// Undo only future placements to recover the sources standing at this
// step. A later removal can also be the first record of a departed unit.
fn nearby(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    plot: PlotId,
    future: &[Delta],
    mut visit: impl FnMut(UnitId, Source),
) {
    let mut units = Vec::new();
    for &d in future {
        let (id, owner, at) = match d {
            Delta::UnitMoved {
                id, owner, from, ..
            }
            | Delta::UnitRemoved {
                id,
                owner,
                plot: from,
            } => (id, owner, Some(from)),
            Delta::UnitSpawned { id, owner, .. } => (id, owner, None),
            _ => continue,
        };
        if !units.iter().any(|&(other, _, _)| other == id) {
            units.push((id, owner, at));
        }
    }
    let mut check = |id, owner, at| {
        if !s.players().get(owner).is_some_and(|p| p.alive) {
            return;
        }
        let src = placement_source(r, s, log, id, owner, at);
        if s.board().geometry().distance(plot, at) <= src.range {
            visit(id, src);
        }
    };
    for (id, u) in s.units().iter() {
        if !units.iter().any(|&(other, _, _)| other == id) {
            check(id, u.owner, u.plot);
        }
    }
    for (id, owner, at) in units {
        if let Some(at) = at {
            check(id, owner, at);
        }
    }
    for (_, player) in s.players().iter().filter(|(_, p)| p.alive) {
        stationed_spies(r, s, player, |src| {
            if s.board().geometry().distance(plot, src.plot) <= src.range {
                visit(UnitId::NONE, src);
            }
        });
    }
}

pub(super) fn stage(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    entries: &[Delta],
    changes: &mut Vec<Change>,
) {
    let Delta::SightGeometryChanged { plot, before } = entries[0] else {
        unreachable!()
    };
    let future = &entries[1..];
    let after = terrain_at(s.board(), plot, future);
    changes.push(Change {
        id: UnitId::NONE,
        claim: None,
        projection: Projection::Terrain {
            plot,
            before,
            after,
        },
        before: None,
        after: None,
        from: BitMask64::EMPTY,
        to: BitMask64::EMPTY,
    });
    nearby(r, s, log, plot, future, |id, src| {
        let before = footprint(r, s, Some(src), entries);
        let after = footprint(r, s, Some(src), future);
        if before == after {
            return;
        }
        let mask = shared::viewers(r, s, src.owner, future);
        changes.push(Change {
            id,
            claim: None,
            projection: Projection::Historical {
                before,
                after,
                refresh: true,
            },
            before: Some(src),
            after: Some(src),
            from: mask,
            to: mask,
        });
    });
}

pub(super) fn discoveries(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    plot: PlotId,
    future: &[Delta],
    observer: PlayerId,
    mut reveal: impl FnMut(usize, bool),
) {
    nearby(r, s, log, plot, future, |_, src| {
        if shared::viewers(r, s, src.owner, future).contains(observer.index()) {
            src.visit_at(r, s.board(), s.districts(), future, &mut reveal);
        }
    });
}
