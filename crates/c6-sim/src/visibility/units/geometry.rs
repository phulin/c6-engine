//! During replay the next edit to a plot supplies its current height.
//! Project only the sources in reach of an edit. Rewind must remove
//! exactly the footprints that forward publication will add.
use super::*;
use c6_state::delta::{SightImprovement, SightTerrain};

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

pub(super) fn improvement_before(plot: PlotId, future: &[Change]) -> Option<SightImprovement> {
    future.iter().find_map(|ch| match ch.projection {
        Projection::Improvement {
            plot: p, before, ..
        } if p == plot => Some(before),
        _ => None,
    })
}

pub(super) type Footprint = Box<[(usize, bool)]>;

#[derive(Clone, Debug, Default)]
pub(super) enum Projection {
    #[default]
    Live,
    Shared {
        plots: Footprint,
        retained: Vec<(PlotId, u32)>,
        blocker: bool,
    },
    Historical {
        before: Footprint,
        after: Footprint,
    },
    District {
        plot: PlotId,
        before: Option<SightDistrict>,
        after: Option<SightDistrict>,
    },
    TribeFounded(c6_core::TribeId),
    Improvement {
        plot: PlotId,
        before: SightImprovement,
        after: SightImprovement,
        constructed: bool,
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
            Self::Shared { plots, .. } => Some(plots),
            _ => None,
        }
    }
}

use c6_state::delta::{PlacedSight, SightDistrict};

pub(crate) fn district_at(
    b: &Board,
    districts: &c6_core::EntityStore<c6_core::DistrictId, c6_state::District>,
    plot: PlotId,
    future: &[Delta],
) -> Option<SightDistrict> {
    future
        .iter()
        .find_map(|d| match *d {
            Delta::SightOriginChanged { plot: p, before } if p == plot => Some(before),
            _ => None,
        })
        .unwrap_or_else(|| districts.get(b.district(plot)?).map(Into::into))
}

pub(super) fn remember_district(
    r: &CompiledRules,
    m: &mut RememberedPlot,
    d: Option<SightDistrict>,
) {
    m.district_kind = d.map_or(c6_core::DistrictKind::NONE, |d| d.kind);
    m.district_city = d.map(|d| d.city);
    m.district_complete = d.is_some_and(|d| d.completed);
    m.navigation &= !(RememberedPlot::DISTRICT_ACTIVE | RememberedPlot::NO_GARRISON);
    if let Some(d) = d.filter(|d| d.active) {
        m.navigation |= RememberedPlot::DISTRICT_ACTIVE;
        if !d.garrison && r.district(d.kind).defensible {
            m.navigation |= RememberedPlot::NO_GARRISON;
        }
    }
    if !d.is_some_and(|d| r.district(d.kind).role == c6_rules::DistrictRole::Center) {
        m.navigation &= !RememberedPlot::NAVIGABLE_CENTER;
    }
}

fn location(d: Delta) -> Option<(PlayerId, UnitInstance, Option<PlotId>)> {
    Some(match d {
        Delta::UnitMoved {
            id, owner, from, ..
        }
        | Delta::UnitRemoved {
            id,
            owner,
            plot: from,
            ..
        } => (owner, UnitInstance::Unit(id), Some(from)),
        Delta::UnitSpawned { id, owner, .. } => (owner, UnitInstance::Unit(id), None),
        Delta::SpyPlaced {
            owner, index, from, ..
        } => (owner, UnitInstance::Spy(index), from),
        _ => return None,
    })
}

fn affected(s: &GameState, src: Source, entries: &[Delta]) -> bool {
    entries.iter().any(|&d| match d {
        Delta::SightOriginChanged { plot, .. } => plot == src.plot,
        Delta::SightGeometryChanged { plot, .. } => {
            s.board().geometry().distance(plot, src.plot) <= src.range
        }
        _ => false,
    })
}

fn stored(s: &GameState, member: UnitInstance, src: Source) -> Option<&PlacedSight> {
    s.placed_sight().iter().find(|p| {
        p.member == member
            && p.owner == src.owner
            && p.origin == src.plot
            && p.range == src.range
            && p.through == src.through
            && p.kind == src.kind
    })
}

/// XP2 UpdateMap removes the list saved at placement. Changing the ground
/// only updates plot memory. A new placement samples the then-current map.
pub(crate) fn visit(
    r: &CompiledRules,
    s: &GameState,
    member: UnitInstance,
    src: Source,
    entries: &[Delta],
    end: usize,
    mut add: impl FnMut(usize, bool),
) {
    let last = entries[..end].iter().rposition(|&d| {
        location(d).is_some_and(|(owner, key, _)| owner == src.owner && key == member)
    });
    if last.is_none()
        && let Some(p) = stored(s, member, src)
    {
        for &(p, d) in &p.plots {
            add(p.index(), d);
        }
        return;
    }
    src.visit_at(
        r,
        s.board(),
        s.districts(),
        &entries[last.map_or(0, |i| i + 1)..],
        add,
    )
}

/// OnUnitDestroyed detaches AdjustUnitSeeHidden before Placement::Remove.
/// SetSeeHiddenType refreshes both footprints with the new type. The
/// unconditional inner ring is withdrawn, but distant detection from the
/// stored placement never receives a decrement.
pub(crate) fn detached_detection(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
) -> Vec<(usize, PlayerId, PlotId)> {
    let entries = log.pending_sight();
    let mut retained = Vec::new();
    for (index, &d) in entries.iter().enumerate() {
        let Delta::UnitRemoved {
            id, owner, plot, ..
        } = d
        else {
            continue;
        };
        if plot.is_none()
            || !log
                .departed_sight(id, owner)
                .is_some_and(|(kind, _)| r.unit(kind).flags.detects_concealed)
        {
            continue;
        }
        let src = placement_source(r, s, log, id, owner, plot);
        visit(
            r,
            s,
            UnitInstance::Unit(id),
            src,
            entries,
            index,
            |i, detected| {
                let target = PlotId::from_index(i);
                if detected && s.board().geometry().distance(plot, target) > 1 {
                    retained.push((index, owner, target));
                }
            },
        );
    }
    retained
}

pub(super) fn placement(
    r: &CompiledRules,
    s: &GameState,
    member: UnitInstance,
    before: Option<Source>,
    after: Option<Source>,
    entries: &[Delta],
    index: usize,
) -> Projection {
    if ![before, after]
        .into_iter()
        .flatten()
        .any(|src| affected(s, src, entries) || stored(s, member, src).is_some())
    {
        return Projection::Live;
    }
    let plots = |src: Option<Source>, end| {
        let mut tiles = vec![];
        if let Some(src) = src {
            visit(r, s, member, src, entries, end, |i, d| tiles.push((i, d)));
        }
        tiles.into_boxed_slice()
    };
    Projection::Historical {
        before: plots(before, index),
        after: plots(after, index + 1),
    }
}

/// The first subsequent departure locates a donor's source even when it
/// no longer exists at publication. A future spawn has no prior position.
pub(crate) fn at_step(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    donor: PlayerId,
    future: &[Delta],
    mut add: impl FnMut(usize, bool),
) {
    let entries = log.pending_sight();
    let mut seen = vec![];
    let mut emit = |key, src| {
        visit(
            r,
            s,
            key,
            src,
            entries,
            entries.len() - future.len(),
            &mut add,
        )
    };
    for &d in future {
        if let Some((owner, key, plot)) = location(d)
            && owner == donor
            && !seen.contains(&key)
        {
            seen.push(key);
            if let Some(plot) = plot {
                match key {
                    UnitInstance::Unit(id) => {
                        emit(key, placement_source(r, s, log, id, owner, plot))
                    }
                    UnitInstance::Spy(_) => {
                        if let Some(src) = spy_source(r, owner, plot) {
                            emit(key, src)
                        }
                    }
                }
            }
        }
    }
    let player = s.players().get(donor).unwrap();
    for &id in &player.units {
        let key = UnitInstance::Unit(id);
        if !seen.contains(&key)
            && let Some(u) = s.units().get(id)
        {
            emit(key, Source::resolve(r, s, u));
        }
    }
    stationed_spies(r, s, player, |key, src| {
        if !seen.contains(&key) {
            emit(key, src)
        }
    });
}

pub(crate) fn retain(
    r: &CompiledRules,
    s: &GameState,
    entries: &[Delta],
) -> Option<Vec<PlacedSight>> {
    let geometry = entries.iter().any(|d| {
        matches!(
            d,
            Delta::SightGeometryChanged { .. } | Delta::SightOriginChanged { .. }
        )
    });
    if !geometry {
        let keep = |p: &PlacedSight| {
            if entries.iter().any(|&d| {
                location(d).is_some_and(|(owner, key, _)| owner == p.owner && key == p.member)
            }) {
                return false;
            }
            match p.member {
                UnitInstance::Unit(id) => s
                    .units()
                    .get(id)
                    .is_some_and(|u| stored(s, p.member, Source::resolve(r, s, u)).is_some()),
                UnitInstance::Spy(_) => true,
            }
        };
        return (!s.placed_sight().iter().all(keep)).then(|| {
            s.placed_sight()
                .iter()
                .filter(|p| keep(p))
                .cloned()
                .collect()
        });
    }
    let mut records = Vec::new();
    let mut save = |member, src: Source| {
        if !affected(s, src, entries) && stored(s, member, src).is_none() {
            return;
        }
        let mut plots = Vec::new();
        visit(r, s, member, src, entries, entries.len(), |i, d| {
            plots.push((PlotId::from_index(i), d))
        });
        let mut live = plots.iter();
        let mut same = true;
        src.visit(r, s.board(), s.districts(), |i, d| {
            same &= live.next() == Some(&(PlotId::from_index(i), d))
        });
        if !same || live.next().is_some() {
            records.push(PlacedSight {
                owner: src.owner,
                member,
                origin: src.plot,
                range: src.range,
                through: src.through,
                kind: src.kind,
                plots: plots.into_boxed_slice(),
            });
        }
    };
    for (_, player) in s.players().iter().filter(|(_, p)| p.alive) {
        for &id in &player.units {
            if let Some(u) = s.units().get(id) {
                save(UnitInstance::Unit(id), Source::resolve(r, s, u));
            }
        }
        stationed_spies(r, s, player, &mut save);
    }
    (records != s.placed_sight()).then_some(records)
}
