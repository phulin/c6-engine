//! A wonder reserves its plot separately from the district roster. The board
//! only exposes its effects once construction has finished.
use super::{queue, reassign_citizens, wonder_sites};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{CityId, EntityId, PlotId, WonderKind};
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

/// Unit commands and Great Person activations both test the unfinished
/// marker against the active building type. A repair marker already
/// passes IsWonderComplete even if the building itself is pillaged.
pub(crate) fn contributor_site(
    state: &GameState,
    actor: c6_core::PlayerId,
    plot: PlotId,
) -> Option<&c6_state::WonderSite> {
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
        // GetDistrictProductionCost looks up the first Canal in the
        // builder's roster, even when SetDistrictType uses another host.
        let price = super::district_cost::price(rules, state, owner, canal, plot);
        connections = sides.map(|side| {
            let n = side?;
            let host = w.state().board().city_owner(n)?;
            let id = queue::reserve_district(rules, w, host, canal, n);
            if host != city {
                w.edit_district(id, |d| d.construction_cost = price);
            }
            super::zoning::connect(w, city, id);
            Some(id)
        });
    }
    super::placement::clear_improvement(rules, w, plot);
    // SetWonderType completes the internal wonder district immediately.
    // Its road survives suspension and losing the race. Panama's adjacent
    // districts are still reservations until OnConstructionComplete.
    super::routes::automatic(rules, w, owner, plot);
    w.place_wonder_site(WonderSite {
        kind,
        city,
        plot,
        connections,
    });
    // PreCreateBuilding clears terrain and resources only after SetWonderType
    // has completed the internal district. Construction listeners (including
    // Rationalism) still see the original features, but no improvement.
    super::building_policies::refresh(rules, w, city);
    crate::diplomacy::agendas::districts::changed(rules, w, owner);
    super::placement::clear_site(rules, w, owner, def.feature_mask, plot);
    gossip::notify(w, Gossip::Wonder(city, kind), owner, None);
    reassign_citizens(rules, w, city);
}

pub(crate) fn resolve_site(rules: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId) {
    let Some(site) = w.take_wonder_site(plot) else {
        return;
    };
    super::building_policies::refresh(rules, w, site.city);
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
        let Some(d) = adjacent_canal(rules, w.state(), n) else {
            continue;
        };
        if d.city == site.city {
            crate::diplomacy::agendas::structure(rules, w, d.city);
            w.remove_district(d.id);
            super::building_policies::refresh(rules, w, d.city);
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

fn adjacent_canal(r: &CompiledRules, s: &GameState, n: PlotId) -> Option<c6_state::District> {
    let d = *s.districts().get(s.board().district(n)?)?;
    (!d.completed && r.district(d.kind).role == c6_rules::DistrictRole::Canal).then_some(d)
}

// OnConstructionComplete scans the current ring in direction order.
// Construction may have lost a connection or gained another adjacent
// canal while the wonder was in production.
pub(crate) fn complete_connections(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: Option<&crate::SimRuntime>,
    city: CityId,
    plot: PlotId,
) {
    w.mark_adjacent_cities_navigable(plot);
    for n in w
        .state()
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        let Some(d) = adjacent_canal(r, w.state(), n) else {
            continue;
        };
        if w.state()
            .cities()
            .get(city)
            .is_some_and(|c| c.zoning.contains(&d.id))
        {
            super::zoning::clear(w, city, d.kind);
        }
        // Acquisition restores the wonder outside a production pass.
        // Only a surviving incomplete neighbor needs a runtime then.
        let rebuilt;
        let runtime = match rt {
            Some(runtime) => runtime,
            None => {
                rebuilt = crate::SimRuntime::rebuild(w.state());
                &rebuilt
            }
        };
        super::construction::finish_district(r, w, runtime, d.city, d.kind, n);
        reassign_citizens(r, w, d.city);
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
        resolve_site(rules, w, plot);
    }
}

pub(super) fn finish(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    runtime: &crate::SimRuntime,
    city: CityId,
    kind: WonderKind,
    plot: PlotId,
    turn: super::production::CityTurn,
) {
    start(rules, w, city, kind, plot);
    // PostCreateBuilding grants two annexations before applying wonder effects.
    if matches!(turn, super::production::CityTurn::Live) {
        super::borders::acquire(rules, w, city, 2);
    }
    super::construction::completion_yields(rules, w, city, rules.wonder(kind).cost, true);
    use crate::progression::government::{Layout, changes_slots};
    let old = changes_slots(rules.wonder(kind)).then(|| {
        Layout::before(
            rules,
            w.state(),
            w.state().cities().get(city).unwrap().owner,
        )
    });
    let guarantees =
        crate::diplomacy::loyalty::Guarantees::before(rules, w.state(), rules.wonder(kind));
    w.complete_wonder(kind, city, plot);
    guarantees.resolve(rules, w);
    super::site_supply_changed(rules, w, plot);
    if rules.wonder(kind).canal {
        complete_connections(rules, w, Some(runtime), city, plot);
    }
    if rules.wonder(kind).work_slots > 0 {
        w.edit_city(city, |c| {
            c.venues.push(c6_state::works::Venue::Wonder(kind))
        });
    }
    if let Some(layout) = old {
        layout.rebuild(rules, w);
    }
    crate::progression::choices::wonder_acquired(rules, w, city, kind);
    crate::diplomacy::agendas::structure(rules, w, city);

    // Orders waiting behind another item have not reserved a site. A
    // suspended order retains its investment even if queued again later.
    let same = |item| matches!(item, ProductionItem::Wonder { kind: k, .. } if k == kind);
    // A private projection cannot settle rival queues. In particular, the
    // current seat may differ from the observer and receive instant salvage.
    let owner = w.state().cities().get(city).unwrap().owner;
    if matches!(turn, super::production::CityTurn::Live) {
        w.report_wonder_completion(owner, kind, plot);
    }
    // RemoveWonderFromCities walks living players and their local city
    // lists. Immediate salvage can complete the next order, so read each
    // site and investment only when the traversal reaches that city.
    let rivals: Vec<_> = w
        .state()
        .players()
        .iter()
        .filter(|(id, p)| {
            p.alive && (matches!(turn, super::production::CityTurn::Live) || *id == owner)
        })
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
                w.player_mut(player)
                    .unwrap()
                    .wonders_lost_plots_mut()
                    .push(plot);
                salvage = whole * 50;
            }
            // SetWonderType destroys the internal district without a worker
            // pass. A new site may redistribute citizens on activation,
            // otherwise the losing city keeps its jobs through growth.
            resolve_site(rules, w, plot);
        }
        if queue::retain_orders(w, id, |order| !same(order.item)) {
            queue::activate_front(rules, w, id);
        }
        // AddSalvageProgress invests immediately for the active owner,
        // after RemoveBuilding has selected the next valid order.
        if salvage > 0 {
            if player == w.state().active_player() {
                super::credit_production(rules, w, runtime, id, salvage);
            } else {
                w.edit_city(id, |c| {
                    c.production_salvage = c.production_salvage.saturating_add(salvage)
                });
            }
            // The account keeps half points. Only the notification uses AsInt().
            if matches!(turn, super::production::CityTurn::Live) {
                w.report_wonder_loss(id, kind, salvage / 100);
            }
        }
    }
}
