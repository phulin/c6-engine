//! A wonder reserves its plot separately from the district roster. The board
//! only exposes its effects once construction has finished.
use super::{queue, reassign_citizens, wonder_sites};
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{GameState, Player, ProductionItem, WonderSite};
use c6_core::{CityId, EntityId, PlotId, WonderKind};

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

/// Unit commands and Great Person activations both test the unfinished
/// marker against the active building type. A repair marker already
/// passes IsWonderComplete even if the building itself is pillaged.
pub(crate) fn contributor_site(
    state: &GameState,
    actor: c6_core::PlayerId,
    plot: PlotId,
) -> Option<&crate::state::WonderSite> {
    let b = state.board();
    let site = b.wonder_site(plot)?;
    let city = state.cities().get(site.city)?;
    (city.owner == actor
        && b.owner(plot) == Some(actor)
        && b.city_owner(plot) == Some(city.id)
        && state.completed_wonder_at(plot).is_none()
        && matches!(city.active_order()?.item, ProductionItem::Wonder{kind,..} if kind==site.kind))
    .then_some(site)
}

pub(super) fn start(w: &mut WorldMut<'_>, city: CityId, kind: WonderKind, plot: PlotId) {
    let rules = w.rules();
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
        && let Some((canal, sides)) = wonder_sites::panama(state, p, plot)
    {
        // GetDistrictProductionCost looks up the first Canal in the
        // builder's roster, even when SetDistrictType uses another host.
        let price = super::district_cost::price(state, owner, canal, plot);
        connections = sides.map(|side| {
            let n = side?;
            let host = w.state().board().city_owner(n)?;
            // PreCreateCanalConnection checks harvest against the future
            // water link. Only the queue owner's resource can be cleared.
            if host == city
                && w.state().board().resource(n).is_some()
                && super::placement::clearing(w.state(), w.players().get(owner).unwrap(), 0, n)
                    .is_ok_and(|c| c.resource)
            {
                w.set_resource(n, c6_core::ResourceKind::NONE);
            }
            let id = queue::reserve_district(w, city, host, canal, n);
            if host != city {
                w.set_district_construction_cost(id, price);
            }
            super::zoning::connect(w, city, id);
            Some(id)
        });
    }
    super::placement::clear_improvement(w, plot);
    // SetWonderType completes the internal wonder district immediately.
    // Its road survives suspension and losing the race. Panama's adjacent
    // districts are still reservations until OnConstructionComplete.
    super::routes::automatic(w, owner, plot);
    w.place_wonder_site(WonderSite {
        kind,
        city,
        plot,
        connections,
    });
    // PreCreateBuilding clears terrain and resources only after SetWonderType
    // has completed the internal district. Construction listeners (including
    // Rationalism) still see the original features, but no improvement.
    super::building_policies::refresh(w, city);
    crate::diplomacy::agendas::districts::changed(w, owner);
    super::placement::clear_site(w, owner, def.feature_mask, plot);
    gossip::notify(w, Gossip::Wonder(city, kind), owner, None);
    reassign_citizens(w, city);
}

pub(crate) fn resolve_site(w: &mut WorldMut<'_>, plot: PlotId) {
    let rules = w.rules();
    let Some(site) = w.take_wonder_site(plot) else {
        return;
    };
    super::building_policies::refresh(w, site.city);
    if !rules.wonder(site.kind).canal {
        return;
    }
    // WonderConstructionComplete calls EditDistrictAt on the losing
    // city, not the owning player. A neighbor retains its unfinished site.
    for n in w
        .state()
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        let Some(d) = adjacent_canal(w.state(), n) else {
            continue;
        };
        if d.city == site.city {
            crate::diplomacy::agendas::structure(w, d.city);
            w.remove_district(d.id);
            super::building_policies::refresh(w, d.city);
        } else if w
            .state()
            .cities()
            .get(site.city)
            .is_some_and(|c| c.zoning.contains(&d.id))
        {
            super::zoning::clear(w, site.city, d.kind);
        }
    }
}

fn adjacent_canal(s: &GameState, n: PlotId) -> Option<crate::state::District> {
    let r = s.rules();
    let d = *s.districts().get(s.board().district(n)?)?;
    (!d.completed && r.district(d.kind).role == c6_rules::DistrictRole::Canal).then_some(d)
}

// OnConstructionComplete scans the current ring in direction order.
// Construction may have lost a connection or gained another adjacent
// canal while the wonder was in production.
pub(crate) fn complete_connections(w: &mut WorldMut<'_>, city: CityId, plot: PlotId) {
    w.mark_adjacent_cities_navigable(plot);
    for n in w
        .state()
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        let Some(d) = adjacent_canal(w.state(), n) else {
            continue;
        };
        if w.state()
            .cities()
            .get(city)
            .is_some_and(|c| c.zoning.contains(&d.id))
        {
            super::zoning::clear(w, city, d.kind);
        }
        super::construction::finish_district(w, d.city, d.kind, n, false);
        reassign_citizens(w, d.city);
    }
}

/// A canal extension may occupy a plot on the far side of a city boundary.
pub(crate) fn abandon(w: &mut WorldMut<'_>, city: CityId) {
    while let Some(plot) = w
        .state()
        .board()
        .wonder_sites()
        .iter()
        .find(|s| s.city == city)
        .map(|s| s.plot)
    {
        resolve_site(w, plot);
    }
}

pub(super) fn finish(w: &mut WorldMut<'_>, city: CityId, kind: WonderKind, plot: PlotId) {
    let rules = w.rules();
    start(w, city, kind, plot);
    // PostCreateBuilding grants two annexations before applying wonder effects.
    super::borders::acquire(w, city, 2);
    super::construction::completion_yields(w, city, rules.wonder(kind).cost, true);
    use crate::progression::government::{Layout, changes_slots};
    let old = changes_slots(rules.wonder(kind))
        .then(|| Layout::before(w.state(), w.state().cities().get(city).unwrap().owner));
    let guarantees = crate::diplomacy::loyalty::Guarantees::before(w.state(), rules.wonder(kind));
    w.complete_wonder(kind, city, plot);
    guarantees.resolve(w);
    super::site_supply_changed(w, plot);
    if rules.wonder(kind).canal {
        complete_connections(w, city, plot);
    }
    if rules.wonder(kind).work_slots > 0 {
        w.add_city_venue(city, crate::state::works::Venue::Wonder(kind));
    }
    if let Some(layout) = old {
        layout.rebuild(w);
    }
    crate::progression::choices::wonder_acquired(w, city, kind);
    crate::diplomacy::agendas::building(w, city);

    let s = w.state();
    let owner = s.cities().get(city).unwrap().owner;
    let turn = s.turn();
    for i in 0..s.players().slot_count() {
        let id = c6_core::PlayerId::new(i as u32);
        let s = w.state();
        let Some(p) = s.players().get(id) else {
            continue;
        };
        if id == owner || !p.alive || p.human_difficulty.is_none() {
            continue;
        }
        let met = s.diplomacy().has_met(id, owner);
        let fact = crate::state::intelligence::KnownWonder {
            kind,
            turn,
            builder: met.then_some(owner),
            plot: (met && p.visible.contains(plot.index())).then_some(plot),
        };
        w.record_wonder_sighting(id, fact);
    }

    // Orders waiting behind another item have not reserved a site. A
    // suspended order retains its investment even if queued again later.
    let same = |item| matches!(item, ProductionItem::Wonder { kind: k, .. } if k == kind);
    // RemoveWonderFromCities walks living players and their local city
    // lists. Immediate salvage can complete the next order, so read each
    // site and investment only when the traversal reaches that city.
    let rivals: Vec<_> = w
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive)
        .flat_map(|(id, p)| p.cities_in_slot_order().map(move |c| (id, c)))
        .filter(|&(_, c)| c != city)
        .collect();
    for (player, id) in rivals {
        let Some(c) = w.state().cities().get(id) else {
            continue;
        };
        let site = w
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
        if site.is_none() && progress.is_none() {
            continue;
        }
        let mut salvage = 0;
        if let Some(plot) = site {
            // XP2 tests GetProgress (whole production) before recording
            // the plot. The list survives reuse and records duplicates.
            let whole = progress.unwrap_or(0) / 100;
            if whole > 0 {
                w.record_wonder_lost_plot(player, plot);
                salvage = whole * 50;
            }
            // SetWonderType destroys the internal district without a worker
            // pass. A new site may redistribute citizens on activation,
            // otherwise the losing city keeps its jobs through growth.
            resolve_site(w, plot);
        }
        if queue::retain_orders(w, id, |order| !same(order.item)) {
            queue::activate_front(w, id);
        }
        // AddSalvageProgress invests immediately for the active owner,
        // after RemoveBuilding has selected the next valid order.
        if salvage > 0 {
            if player == w.state().active_player() {
                super::credit_production(w, id, salvage);
            } else {
                w.add_city_production_salvage(id, salvage);
            }
            // The account keeps half points. Only the notification uses AsInt().
        }
    }
}
