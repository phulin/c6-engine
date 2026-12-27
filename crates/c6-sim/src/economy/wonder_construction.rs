//! A wonder reserves its plot separately from the district roster. The board
//! only exposes its effects once construction has finished.
use super::{queue, reassign_citizens, wonder_sites};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{CityId, ImprovementKind, PlotId, WonderKind};
use c6_rules::CompiledRules;
use c6_state::{GameState, Player, ProductionItem, WonderSite, WorldMut};

pub(super) fn started<'a>(
    state: &'a GameState,
    player: &Player,
    kind: WonderKind,
) -> Option<&'a WonderSite> {
    state
        .board()
        .wonder_sites()
        .iter()
        .find(|s| s.kind == kind && player.cities.contains(&s.city))
}

pub(super) fn start(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: WonderKind,
    plot: PlotId,
) {
    let state = w.state();
    if state.board().has_structure(plot) {
        return;
    }
    let Some(owner) = state.cities().get(city).map(|c| c.owner) else {
        return;
    };
    let def = rules.wonder(kind);
    let mut connections = [None; 2];
    if def.canal
        && let Some(p) = state.players().get(owner)
        && let Some((canal, sides)) = wonder_sites::panama(rules, state, p, plot)
    {
        connections = sides.map(|side| {
            let n = side?;
            let host = w.state().board().city_owner(n)?;
            Some(queue::reserve_district(rules, w, host, canal, n))
        });
    }
    gossip::notify(w, Gossip::Wonder(city, kind), owner, None);
    super::placement::clear_site(rules, w, owner, def.feature_mask, plot);
    w.set_improvement(plot, ImprovementKind::NONE);
    w.place_wonder_site(WonderSite {
        kind,
        city,
        plot,
        connections,
    });
    reassign_citizens(rules, w, city);
}

pub(crate) fn resolve_site(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    plot: PlotId,
    complete: bool,
) {
    let Some(site) = w.take_wonder_site(plot) else {
        return;
    };
    for id in site.connections.into_iter().flatten() {
        let Some(host) = w.state().districts().get(id).map(|d| d.city) else {
            continue;
        };
        if complete {
            w.edit_district(id, |d| d.completed = true);
        } else {
            w.remove_district(id);
        }
        reassign_citizens(rules, w, host);
    }
}

/// A canal extension may occupy a plot on the far side of a city boundary.
pub(crate) fn abandon(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    while let Some(plot) = w
        .state()
        .board()
        .wonder_sites()
        .iter()
        .find(|s| s.city == city)
        .map(|s| s.plot)
    {
        resolve_site(rules, w, plot, false);
    }
}

pub(super) fn finish(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    runtime: &crate::SimRuntime,
    city: CityId,
    kind: WonderKind,
    plot: PlotId,
) {
    start(rules, w, city, kind, plot);
    // PostCreateBuilding grants two annexations before applying wonder effects.
    super::borders::acquire(rules, w, city, 2);
    resolve_site(rules, w, plot, true);
    use crate::progression::government::{Layout, changes_slots};
    let old = changes_slots(rules.wonder(kind)).then(|| {
        Layout::before(
            rules,
            w.state(),
            w.state().cities().get(city).unwrap().owner,
        )
    });
    w.complete_wonder(kind, city, plot);
    if rules.wonder(kind).work_slots > 0 {
        w.edit_city(city, |c| {
            c.venues.push(c6_state::works::Venue::Wonder(kind))
        });
    }
    if let Some(layout) = old {
        layout.rebuild(rules, w);
    }
    crate::progression::choices::wonder_acquired(rules, w, city, kind);

    // Orders waiting behind another item have not reserved a site. A
    // suspended order retains its investment even if queued again later.
    let same = |item| matches!(item, ProductionItem::Wonder { kind: k, .. } if k == kind);
    let rivals: Vec<_> = w
        .state()
        .cities()
        .iter()
        .filter(|(id, _)| *id != city)
        .filter_map(|(id, c)| {
            let plot = w
                .state()
                .board()
                .wonder_sites()
                .iter()
                .find(|s| s.city == id && s.kind == kind)
                .map(|s| s.plot);
            let progress = c
                .queue
                .iter()
                .chain(&c.suspended)
                .filter(|o| same(o.item))
                .map(|o| o.progress)
                .max();
            (plot.is_some() || progress.is_some()).then_some((
                id,
                plot,
                progress.unwrap_or(0),
                c.active_order().is_some_and(|o| same(o.item)),
            ))
        })
        .collect();
    for (id, site, progress, changed) in rivals {
        let mut salvage = 0;
        if let Some(plot) = site {
            // BuildQueue reads the whole progress before multiplying by 50%.
            salvage = progress / 100 * 50;
            resolve_site(rules, w, plot, false);
            reassign_citizens(rules, w, id);
        }
        w.edit_city(id, |c| {
            c.queue.retain(|order| !same(order.item));
            c.suspended.retain(|order| !same(order.item));
        });
        if changed {
            queue::activate_front(rules, w, id);
        }
        // AddSalvageProgress invests immediately for the active owner,
        // after RemoveBuilding has selected the next valid order.
        if salvage > 0 {
            if w.state().cities().get(id).unwrap().owner == w.state().active_player() {
                super::credit_production(rules, w, runtime, id, salvage);
            } else {
                w.edit_city(id, |c| {
                    c.production_salvage = c.production_salvage.saturating_add(salvage)
                });
            }
        }
    }
}
