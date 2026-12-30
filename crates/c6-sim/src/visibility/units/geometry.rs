//! A source keeps its placement footprint when the ground changes.
//! Only the exceptional footprints that differ from live geometry are saved.
use super::*;
use crate::state::reports::{PlacedSight, SightDistrict, SightTerrain};

#[derive(Clone, Copy)]
pub(crate) enum Previous {
    Terrain(PlotId, SightTerrain),
    District(PlotId, Option<SightDistrict>),
}

pub(crate) fn terrain_at(b: &Board, plot: PlotId, previous: Option<Previous>) -> SightTerrain {
    match previous {
        Some(Previous::Terrain(p, t)) if p == plot => t,
        _ => SightTerrain::read(b, plot),
    }
}
pub(crate) fn district_at(
    b: &Board,
    districts: &c6_core::EntityStore<c6_core::DistrictId, crate::state::District>,
    plot: PlotId,
    previous: Option<Previous>,
) -> Option<SightDistrict> {
    match previous {
        Some(Previous::District(p, d)) if p == plot => d,
        _ => districts.get(b.district(plot)?).map(Into::into),
    }
}
type Footprint = Box<[(usize, bool)]>;
#[derive(Clone, Debug, Default)]
pub(super) enum Projection {
    #[default]
    Live,
    Shared {
        plots: Footprint,
        retained: Vec<(PlotId, u32)>,
        blocker: bool,
    },
    Historical(Footprint),
}
impl Projection {
    pub(super) fn recorded(&self, adding: bool) -> Option<&[(usize, bool)]> {
        match self {
            Self::Historical(plots) if !adding => Some(plots),
            Self::Shared { plots, .. } => Some(plots),
            _ => None,
        }
    }
}
fn stored(s: &GameState, key: UnitInstance, src: Source) -> Option<&PlacedSight> {
    s.placed_sight().iter().find(|p| {
        p.owner == src.owner
            && p.member == key
            && p.origin == src.plot
            && p.kind == src.kind
            && p.range == src.range
            && p.through == src.through
    })
}
pub(super) fn take(w: &mut WorldMut, key: UnitInstance, before: Option<Source>) -> Projection {
    let Some(src) = before else {
        return Projection::Live;
    };
    let Some(p) = stored(w.state(), key, src) else {
        return Projection::Live;
    };
    let plots = p.plots.iter().map(|&(p, d)| (p.index(), d)).collect();
    let records = w
        .state()
        .placed_sight()
        .iter()
        .filter(|r| r.member != key || r.owner != src.owner)
        .cloned()
        .collect();
    w.replace_placed_sight(records);
    Projection::Historical(plots)
}
pub(crate) fn visit(
    r: &CompiledRules,
    s: &GameState,
    key: UnitInstance,
    src: Source,
    mut add: impl FnMut(usize, bool),
) {
    if let Some(stored) = stored(s, key, src) {
        for &(p, d) in &stored.plots {
            add(p.index(), d);
        }
    } else {
        src.visit(r, s.board(), s.districts(), add);
    }
}
pub(crate) fn direct(
    r: &CompiledRules,
    s: &GameState,
    donor: PlayerId,
    mut add: impl FnMut(usize, bool),
) {
    let player = s.players().get(donor).unwrap();
    for &id in &player.units {
        if let Some(u) = s.units().get(id).filter(|u| u.plot.is_some()) {
            visit(
                r,
                s,
                UnitInstance::Unit(id),
                Source::resolve(r, s, u),
                &mut add,
            );
        }
    }
    stationed_spies(r, s, player, |key, src| visit(r, s, key, src, &mut add));
}
pub(crate) fn preserve(
    r: &CompiledRules,
    w: &mut WorldMut,
    plot: PlotId,
    terrain: Option<SightTerrain>,
    district: Option<SightDistrict>,
) {
    let s = w.state();
    let old = terrain.map_or(Previous::District(plot, district), |t| {
        Previous::Terrain(plot, t)
    });
    let mut records = Vec::new();
    let mut save = |member, src: Source| {
        let existing = stored(s, member, src);
        if existing.is_none()
            && src.plot != plot
            && (terrain.is_none() || s.board().geometry().distance(src.plot, plot) > src.range)
        {
            return;
        }
        let mut plots = Vec::new();
        if let Some(p) = existing {
            plots.extend_from_slice(&p.plots);
        } else {
            src.visit_at(r, s.board(), s.districts(), Some(old), |i, d| {
                plots.push((PlotId::from_index(i), d))
            });
        }
        let mut prior = plots.iter();
        let mut same = true;
        src.visit(r, s.board(), s.districts(), |i, d| {
            same &= prior.next() == Some(&(PlotId::from_index(i), d))
        });
        if !same || prior.next().is_some() {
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
    for (_, p) in s.players().iter().filter(|(_, p)| p.alive) {
        for &id in &p.units {
            if let Some(u) = s.units().get(id).filter(|u| u.plot.is_some()) {
                save(UnitInstance::Unit(id), Source::resolve(r, s, u));
            }
        }
        stationed_spies(r, s, p, &mut save);
    }
    if records != s.placed_sight() {
        w.replace_placed_sight(records);
    }
}
