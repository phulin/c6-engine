//! A placed wonder uses the internal Wonder district. The board's wonder
//! index only contains completed wonders, so unfinished sites cannot confer
//! yields, tourism, a bridge or a navigable canal.
use super::{queue, reassign_citizens, wonder_sites};
use c6_core::{CityId, EntityId, PlotId, WonderKind};
use c6_rules::{CompiledRules, DistrictRole};
use c6_state::{District, GameState, Player, ProductionItem, WorldMut};

pub(super) fn started<'a>(
    rules: &CompiledRules,
    state: &'a GameState,
    player: &Player,
    kind: WonderKind,
) -> Option<&'a District> {
    player
        .cities
        .iter()
        .filter_map(|&id| state.cities().get(id))
        .flat_map(|c| &c.districts)
        .filter_map(|&id| state.districts().get(id))
        .find(|d| !d.completed && d.wonder == Some(kind) && rules.district(d.kind).internal_only)
}

pub(super) fn start(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: WonderKind,
    plot: PlotId,
) {
    let state = w.state();
    if state.board().district(plot).is_some() {
        return;
    }
    let Some(center) = rules.districts.iter().find(|d| d.internal_only) else {
        return;
    };
    if rules.wonder(kind).canal
        && let Some(p) = state
            .cities()
            .get(city)
            .and_then(|c| state.players().get(c.owner))
        && let Some((canal, connections)) = wonder_sites::panama(rules, state, p, plot)
    {
        for n in connections.into_iter().flatten() {
            if let Some(host) = w.state().board().city_owner(n) {
                queue::reserve_site(rules, w, host, canal, n, Some(kind));
            }
        }
    }
    queue::reserve_site(rules, w, city, center.kind, plot, Some(kind));
}

fn connections(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    plot: PlotId,
    kind: WonderKind,
    complete: bool,
) {
    if !rules.wonder(kind).canal {
        return;
    }
    for n in w
        .state()
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        let s = w.state();
        let Some(d) = s
            .board()
            .district(n)
            .and_then(|id| s.districts().get(id))
            .copied()
        else {
            continue;
        };
        if d.wonder != Some(kind)
            || d.completed
            || rules.district(d.kind).role != DistrictRole::Canal
            || s.board().owner(n) != s.board().owner(plot)
        {
            continue;
        }
        if complete {
            w.edit_district(d.id, |d| {
                d.completed = true;
                d.wonder = None;
            });
        } else {
            w.remove_district(d.id);
        }
        reassign_citizens(rules, w, d.city);
    }
}

/// The construction plot is destroyed on city transfer even if a canal
/// extension was placed on the far side of a city boundary.
pub(crate) fn abandon(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let site = c
        .districts
        .iter()
        .filter_map(|&id| w.state().districts().get(id))
        .find_map(|d| {
            d.wonder
                .filter(|&k| {
                    !d.completed && rules.district(d.kind).internal_only && rules.wonder(k).canal
                })
                .map(|k| (d.plot, k))
        });
    if let Some((plot, kind)) = site {
        connections(rules, w, plot, kind, false);
    }
}

pub(super) fn finish(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: WonderKind,
    plot: PlotId,
) {
    start(rules, w, city, kind, plot);
    if let Some(id) = w.state().board().district(plot)
        && w.state()
            .districts()
            .get(id)
            .is_some_and(|d| d.wonder == Some(kind))
    {
        w.edit_district(id, |d| {
            d.completed = true;
            d.suspended_progress = 0;
            d.suspended_fraction = 0;
        });
    }
    connections(rules, w, plot, kind, true);
    w.complete_wonder(kind, city, plot);

    // Resolve all rival starts now, including suspended sites. Orders still
    // waiting behind another item are removed without earning a refund.
    let same = |item| matches!(item, ProductionItem::Wonder { kind: k, .. } if k == kind);
    let rivals: Vec<_> = w
        .state()
        .cities()
        .iter()
        .filter(|(id, _)| *id != city)
        .filter_map(|(id, c)| {
            let site = c
                .districts
                .iter()
                .filter_map(|&did| w.state().districts().get(did))
                .find(|d| {
                    d.wonder == Some(kind) && !d.completed && rules.district(d.kind).internal_only
                })
                .copied();
            let order = c.queue.iter().find(|o| same(o.item));
            (site.is_some() || order.is_some()).then_some((id, site, order.map(|o| o.progress)))
        })
        .collect();
    for (id, site, progress) in rivals {
        let mut salvage = 0;
        if let Some(d) = site {
            // BuildQueue reads the whole progress before multiplying by 50%.
            salvage = progress.unwrap_or(d.suspended_progress) / 100 * 50;
            connections(rules, w, d.plot, kind, false);
            w.remove_district(d.id);
            reassign_citizens(rules, w, id);
        }
        let changed = w
            .state()
            .cities()
            .get(id)
            .and_then(|c| c.active_order())
            .is_some_and(|o| same(o.item));
        w.edit_city(id, |c| {
            c.queue.retain(|order| !same(order.item));
            c.production_salvage = c.production_salvage.saturating_add(salvage);
        });
        if changed {
            queue::activate_front(rules, w, id);
        }
    }
}
