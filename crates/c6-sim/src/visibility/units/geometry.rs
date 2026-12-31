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
pub(in crate::visibility) fn restore(
    r: &CompiledRules,
    s: &GameState,
    key: UnitInstance,
    source: Source,
    mut plots: Vec<(PlotId, bool)>,
) -> Footprint {
    plots.clear();
    visit(r, s, key, source, |i, d| {
        plots.push((PlotId::from_index(i), d))
    });
    Footprint { source, plots }
}

pub(in crate::visibility) fn rebuild_units(
    r: &CompiledRules,
    s: &GameState,
    index: &mut Vec<Option<Footprint>>,
    players: BitMask64,
) {
    index.resize(s.units().slot_count(), None);
    for i in players.iter_ones() {
        let Some(p) = s.players().get(PlayerId::from_index(i)) else {
            continue;
        };
        for &id in &p.units {
            let slot = &mut index[id.index()];
            let plots = slot.take().map(|f| f.plots).unwrap_or_default();
            if let Some(unit) = s.units().get(id).filter(|u| u.plot.is_some()) {
                *slot = Some(restore(
                    r,
                    s,
                    UnitInstance::Unit(id),
                    Source::resolve(r, s, unit),
                    plots,
                ));
            }
        }
    }
}

pub(crate) fn preserve(w: &mut WorldMut, old: Previous) {
    if !w.runtime().is_live() {
        return;
    }
    let r = w.rules();
    let s = w.state();
    let (plot, terrain) = match old {
        Previous::Terrain(p, _) => (p, true),
        Previous::District(p, _) => (p, false),
    };
    let mut records = Vec::new();
    let mut save = |member, src: Source, placed: Option<&[(PlotId, bool)]>| {
        let existing = stored(s, member, src);
        if existing.is_none()
            && src.plot != plot
            && (!terrain || s.board().geometry().distance(src.plot, plot) > src.range)
        {
            return;
        }
        let mut previous = Vec::new();
        let plots: &[(PlotId, bool)] = if let Some(plots) = placed {
            plots
        } else if let Some(p) = existing {
            &p.plots
        } else {
            // Spies have no unit slot. Recover their prior rays from the edit.
            src.visit_at(r, s.board(), s.districts(), Some(old), |i, d| {
                previous.push((PlotId::from_index(i), d))
            });
            &previous
        };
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
                plots: plots.into(),
            });
        }
    };
    for (_, p) in s.players().iter().filter(|(_, p)| p.alive) {
        for &id in &p.units {
            if let Some(Some(f)) = w.runtime().unit_sight.get(id.index()) {
                save(UnitInstance::Unit(id), f.source, Some(&f.plots));
            }
        }
        stationed_spies(r, s, p, |key, src| save(key, src, None));
    }
    if records != s.placed_sight() {
        w.replace_placed_sight(records);
    }
}
