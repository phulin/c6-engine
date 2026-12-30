//! Flood barriers apply to the owning city, including plots outside work range.
//! Water damage is reversible until the second event for that elevation.
use crate::WorldMut;
use crate::economy;
use crate::state::{City, GameState, ProductionItem};
use c6_core::{CityId, PlotId, ResourceKind, RouteTier};
use c6_rules::{CompiledRules, Feature, Terrain};

pub(crate) fn multiplier(s: &GameState, city: &City) -> i32 {
    // XP2 counts submerged tiles for pricing, even though they cannot
    // qualify a city to begin construction.
    let count = city
        .territory
        .iter()
        .filter(|&&p| s.board().city_owner(p) == Some(city.id) && s.board().lowland(p).is_some())
        .count();
    count as i32 * (i32::from(s.climate().phase) + 1)
}

fn protected(r: &CompiledRules, s: &GameState, p: PlotId) -> bool {
    s.board()
        .city_owner(p)
        .and_then(|id| s.cities().get(id))
        .is_some_and(|c| {
            c.buildings
                .iter_ones()
                .any(|i| r.buildings[i].blocks_coastal_flooding)
        })
}

pub(crate) fn clear_floods(w: &mut WorldMut<'_>, city: CityId) {
    let s = w.state();
    let plots: Vec<_> = s
        .cities()
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|&p| s.board().is_flooded(p) && s.board().city_owner(p) == Some(city))
        .collect();
    for plot in plots {
        w.set_flooded(plot, false);
    }
}

pub(crate) fn claim(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, p: PlotId) {
    // Annexation reconstructs a capturable improvement when its owner changes.
    let map = w.state().board();
    let rebuilt = map.improvement(p).is_some()
        && map.improvement_owner(p) != w.state().cities().get(city).map(|c| c.owner);
    w.transfer_territory(city, p);
    if rebuilt {
        crate::progression::constructed_improvement(r, w, p);
    }
    if w.state().board().is_flooded(p) && protected(r, w.state(), p) {
        w.set_flooded(p, false);
    }
}

#[cfg(test)]
pub(crate) fn apply(r: &CompiledRules, w: &mut WorldMut<'_>, phase: u8) {
    apply_with_events(r, w, phase, &mut Vec::new());
}

pub(super) fn apply_with_events(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    phase: u8,
    events: &mut Vec<crate::GameEvent>,
) {
    let mut mitigated = Vec::new();
    let mut changed_terrain = false;
    for i in 0..w.state().board().lowland_order().len() {
        let p = w.state().board().lowland_order()[i];
        let s = w.state();
        let Some(zone) = s.board().lowland(p) else {
            continue;
        };
        if (phase != zone.flood_phase() && phase != zone.submerge_phase())
            || s.city_at_plot(p).is_some()
        {
            continue;
        }
        if protected(r, s, p) {
            // Only the first sea-level event for an elevation dispatches
            // OnCoastalFloodMitigated. Submersion is a separate operation.
            if phase == zone.flood_phase()
                && let Some(city) = s.board().city_owner(p)
                && let Some(c) = s.cities().get(city)
                && let Some(owner) = s.players().get(c.owner)
                && let Some(local) = owner.local_city_id(city)
            {
                mitigated.push((local, c.owner, city, c.plot, zone));
            }
            continue;
        }
        if phase == zone.flood_phase() {
            w.set_flooded(p, true);
            crate::disasters::damage_structures(r, w, p);
            w.set_route_pillaged(p, true);
        } else {
            submerge(r, w, p);
            changed_terrain = true;
        }
    }
    // FloodCoast dispatches its set after the damage pass. ComponentID
    // compares the packed local city ID before the player ID, so map
    // traversal order cannot decide which city earns the first moment.
    mitigated.sort_unstable_by_key(|&(local, player, ..)| (local, player));
    mitigated.dedup_by_key(|entry| entry.2);
    for (_, player, city, center, lowland) in mitigated {
        let before = w.state().players().get(player).unwrap().ages.era_score;
        crate::progression::ages::record_with_rules(
            r,
            w,
            player,
            crate::progression::ages::Moment::First(crate::state::MomentKey::CoastalFloodPrevented),
        );
        events.push(crate::GameEvent::CoastalFloodMitigated {
            player,
            city,
            center,
            lowland,
            era_score: w.state().players().get(player).unwrap().ages.era_score - before,
        });
    }
    if changed_terrain {
        w.recompute_fresh_water();
    }
    let mut melt = Vec::new();
    w.edit_climate(|c| {
        c.melting_ice.retain(|&(p, loss)| {
            if phase == loss {
                melt.push(p);
            }
            phase != loss
        })
    });
    for p in melt {
        if w.state().board().feature(p) == Feature::Ice {
            w.set_feature(p, Feature::None);
        }
    }
}

fn submerge(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) {
    w.submerge_lowland(p);
    if w.state().board().has_camp(p) {
        w.remove_camp(r, p);
    }
    if w.state().board().has_goody(p) {
        w.take_goody(p);
    }
    if w.state().board().improvement(p).is_some() {
        w.remove_improvement(r, p);
        economy::site_supply_changed(r, w, p);
    } else if let Some(id) = w.state().board().district(p) {
        economy::district_loss::submerged(r, w, id);
    }
    // XP2 hosts a completed wonder on an internal district. Removing
    // that district strips the building and its ongoing effects. One-time
    // construction rewards and the world instance count survive.
    if let Some(kind) = w.state().board().wonder(p)
        && let Some(city) = w.state().wonder_city(kind)
        && let Some(owner) = w.state().cities().get(city).map(|c| c.owner)
    {
        use crate::progression::government::{Layout, changes_slots};
        let active = !w.state().board().wonder_pillaged(kind);
        let layout =
            (active && changes_slots(r.wonder(kind))).then(|| Layout::before(r, w.state(), owner));
        if active {
            economy::wonders::change_existing(r, w, owner, kind, false);
        }
        let guarantees =
            crate::diplomacy::loyalty::Guarantees::before(r, w.state(), r.wonder(kind));
        w.destroy_wonder(p);
        guarantees.resolve(r, w);
        economy::building_policies::refresh(r, w, city);
        economy::site_supply_changed(r, w, p);
        if !active
            && economy::queue::retain_orders(
                w,
                city,
                |o| !matches!(o.item, ProductionItem::Wonder {kind: k, ..} if k == kind),
            )
        {
            economy::queue::activate_front(r, w, city);
        }
        if let Some(layout) = layout {
            layout.rebuild(r, w);
        }
    }
    if let Some(site) = w.state().board().wonder_site(p).copied() {
        // RemoveDistrictBuildings addresses the construction account,
        // which may differ from the wonder's actual building location.
        // A marker left after a prior repair no longer owns that account.
        let account = w
            .state()
            .board()
            .wonder_repair_plot(site.kind)
            .or_else(|| (!w.state().wonder_ever_built(site.kind)).then_some(p));
        economy::wonder_construction::resolve_site(r, w, p);
        if account == Some(p)
            && economy::queue::retain_orders(
                w,
                site.city,
                |o| !matches!(o.item, ProductionItem::Wonder {kind,..} if kind==site.kind),
            )
        {
            economy::queue::activate_front(r, w, site.city);
        }
    }
    w.set_route(p, RouteTier::None);
    crate::movement::borders::submerging(r, w, p);
    w.set_feature(p, Feature::None);
    w.remove_coastal_edges(p);
    w.set_terrain(p, Terrain::Coast, false);
    if w.state()
        .board()
        .resource(p)
        .is_some_and(|k| !r.resource(k).sea_resource)
    {
        w.set_resource(p, ResourceKind::NONE);
    }
}
