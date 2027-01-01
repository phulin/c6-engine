//! ViewPlotContents calls ViewUnit for each map layer before the sight
//! manager dispatches OnPlotRevealed for the unit adding sight.
use super::*;
use crate::state::PlayerKind;

pub(super) fn observe(
    w: &mut WorldMut<'_>,
    ch: &Change,
    unit: c6_core::UnitId,
    src: Source,
    plot: PlotId,
) {
    let s = w.state();
    if !s
        .players()
        .get(src.owner)
        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
    {
        return;
    }
    let tribe = ch.tribe;
    let scout = tribe.filter(|_| ch.scout);
    let clans = s.clan_claim_counter().is_some();
    let owner = s.board().owner(plot);
    if clans {
        let mut foreign = Vec::new();
        contacts::unit_contacts(s, &w.runtime().contacts, plot, |owner| {
            if owner != src.owner {
                foreign.push(owner);
            }
        });
        if !foreign.is_empty() {
            let observers: Vec<_> = s
                .units_at(src.plot)
                .filter_map(|id| s.units().get(id))
                .filter(|u| u.owner == src.owner)
                .filter_map(|u| u.tribe)
                .collect();
            for target in foreign {
                for &id in &observers {
                    w.add_tribe_incite_target(id, target);
                }
            }
        }
        if let (Some(id), Some(owner)) = (tribe, owner) {
            w.add_tribe_incite_target(id, owner);
        }
    }
    if let (Some(id), Some(owner)) = (scout, owner)
        && (w.board().has_structure(plot)
            || w.state().city_at_plot(plot).is_some()
            || crate::state::reports::SightImprovement::read(w.board(), plot).present())
    {
        crate::world::barbarians::raids::sighting(w, id, unit, plot, owner);
    }
}
