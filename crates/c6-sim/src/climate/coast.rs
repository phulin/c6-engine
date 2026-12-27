//! Flood barriers apply to the owning city, including plots outside work range.
//! Water damage is reversible until the second event for that elevation.
use crate::economy;
use c6_core::{CityId, DistrictId, ImprovementKind, PlotId, ResourceKind, RouteTier};
use c6_rules::{CompiledRules, Feature, Mission, Terrain};
use c6_state::{City, GameState, ProductionItem, WorldMut};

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

pub(super) fn apply(r: &CompiledRules, w: &mut WorldMut<'_>, phase: u8) {
    let mut affected = Vec::new();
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
                && !mitigated.contains(&city)
            {
                mitigated.push(city);
            }
            continue;
        }
        if let Some(city) = s.board().city_owner(p)
            && !affected.contains(&city)
        {
            affected.push(city);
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
    for city in mitigated {
        if let Some(c) = w.state().cities().get(city) {
            crate::progression::ages::record_with_rules(
                r,
                w,
                c.owner,
                crate::progression::ages::Moment::First(c6_state::MomentKey::CoastalFloodPrevented),
            );
        }
    }
    if changed_terrain {
        w.recompute_fresh_water();
    }
    for city in affected {
        economy::reassign_citizens(r, w, city);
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
        w.set_improvement(p, ImprovementKind::NONE);
    } else if let Some(id) = w.state().board().district(p) {
        destroy_district(r, w, id);
    }
    // XP2 hosts a completed wonder on an internal district. Removing
    // that district strips the building and its ongoing effects. One-time
    // construction rewards and the world instance count survive.
    if let Some(kind) = w.state().board().wonder(p)
        && let Some(city) = w.state().wonder_city(kind)
        && let Some(owner) = w.state().cities().get(city).map(|c| c.owner)
    {
        use crate::progression::government::{Layout, changes_slots};
        let layout = changes_slots(r.wonder(kind)).then(|| Layout::before(r, w.state(), owner));
        economy::wonders::change_existing(r, w, owner, kind, false);
        w.destroy_wonder(p);
        if let Some(layout) = layout {
            layout.rebuild(r, w);
        }
    }
    if let Some(site) = w.state().board().wonder_site(p).copied() {
        economy::wonder_construction::resolve_site(r, w, p, false);
        if economy::queue::retain_orders(
            w,
            site.city,
            |o| !matches!(o.item, ProductionItem::Wonder {plot,..} if plot==p),
        ) {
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

fn destroy_district(r: &CompiledRules, w: &mut WorldMut<'_>, id: DistrictId) {
    let Some(d) = w.state().districts().get(id).copied() else {
        return;
    };
    let def = r.district(d.kind);
    let linked = |kind| d.kind == kind || def.replaces == Some(kind);
    let owner = w.state().cities().get(d.city).unwrap().owner;
    abort_missions(r, w, d.city, id);
    let city = w.state().cities().get(d.city).unwrap();
    let mut affected = c6_core::BitMask128::default();
    for b in &r.buildings {
        if linked(b.district) && city.building_plot(b.kind).is_none_or(|p| p == d.plot) {
            affected.insert(b.kind.index());
        }
    }
    for building in r
        .buildings
        .iter()
        .filter(|b| affected.contains(b.kind.index()))
    {
        if w.state()
            .cities()
            .get(d.city)
            .unwrap()
            .has_building(building.kind)
        {
            if building.government_tier > 0 {
                crate::progression::government::lose_legacy(r, w, owner, building.government_tier);
            }
            w.remove_city_building(d.city, building.kind);
            w.edit_works(d.city, |works| {
                works.retain(|work| {
                    work.slot.venue != c6_state::works::Venue::Building(building.kind)
                })
            });
        }
    }
    let keep = |o: &c6_state::ProductionOrder| match o.item {
        ProductionItem::District { kind, .. } => d.completed || kind != d.kind,
        ProductionItem::RepairDistrict(site) => site != id,
        ProductionItem::Building(b) | ProductionItem::RepairBuilding(b) => {
            !affected.contains(b.index())
        }
        _ => true,
    };
    let changed = economy::queue::retain_orders(w, d.city, keep);
    w.remove_district(id);
    economy::district_cost::refresh_all(r, w, owner);
    if changed {
        economy::queue::activate_front(r, w, d.city);
    }
}

fn abort_missions(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, id: DistrictId) {
    let mut abort = Vec::new();
    for (player, owner) in w.state().players().iter() {
        for (i, spy) in owner.espionage.spies.iter().enumerate() {
            let Some(station) = spy.and_then(|s| s.station).filter(|s| s.city == city) else {
                continue;
            };
            let Some(job) = station.assignment else {
                continue;
            };
            if job.mission == Mission::GuardDistrict(id)
                || crate::espionage::mission_site(r, w.state(), city, job.mission) == Some(id)
            {
                abort.push((player, i));
            }
        }
    }
    for (player, i) in abort {
        w.edit_spies(player, |spies| {
            if let Some(station) = spies[i].as_mut().and_then(|s| s.station.as_mut()) {
                station.assignment = None;
            }
        });
    }
}
