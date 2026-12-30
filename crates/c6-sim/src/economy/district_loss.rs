//! Districts::RemoveDistrict by location and by type have different
//! effects on repeatable districts and their suspended production.
use super::{district_cost, queue, zoning};
use crate::WorldMut;
use crate::state::{District, ProductionItem};
use c6_core::{CityId, DistrictId};
use c6_rules::{CompiledRules, Mission};

pub(crate) fn submerged(r: &CompiledRules, w: &mut WorldMut<'_>, id: DistrictId) {
    if let Some(d) = w.state().districts().get(id).copied()
        && remove(r, w, d)
    {
        queue::activate_front(r, w, d.city);
    }
}

fn first(w: &WorldMut<'_>, d: District) -> Option<District> {
    let s = w.state();
    s.cities()
        .get(d.city)?
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|other| other.kind == d.kind)
        .copied()
}

// River races and culture bombs call both Districts::RemoveDistrict
// and BuildQueue::RemoveDistrict by type, in that order.
pub(super) fn by_type(r: &CompiledRules, w: &mut WorldMut<'_>, d: District) -> bool {
    let changed = first(w, d).is_some_and(|found| remove(r, w, found));
    let popped = remove_orders(r, w, d);
    changed || popped
}

// JustRemoveDistrict only destroys the first instance if incomplete.
// All zoning orders of the type are popped, including repairs. The
// surviving zoning plot keeps its progress even if its order is removed.
pub(crate) fn remove_orders(r: &CompiledRules, w: &mut WorldMut<'_>, d: District) -> bool {
    if let Some(other) = first(w, d).filter(|other| !other.completed) {
        // XP1 permits tech theft at a Campus still under construction.
        // Removing its order can therefore also remove a live spy post.
        abort_missions(r, w, other.city, other.id);
        w.remove_district(other.id);
        super::building_policies::refresh(r, w, other.city);
        let owner = w.state().cities().get(d.city).unwrap().owner;
        district_cost::refresh_type(r, w, owner, d.kind);
    }
    let s = w.state();
    let c = s.cities().get(d.city).unwrap();
    let repair_ids = c
        .districts
        .iter()
        .copied()
        .filter(|&id| {
            s.districts()
                .get(id)
                .is_some_and(|other| other.kind == d.kind && other.pillaged)
        })
        .collect::<Vec<_>>();
    let keep = |o: &crate::state::ProductionOrder| match o.item {
        ProductionItem::District { kind, .. } => kind != d.kind,
        ProductionItem::RepairDistrict(id) => !repair_ids.contains(&id),
        _ => true,
    };
    if let Some(site) = c
        .zoning
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|site| site.kind == d.kind)
        && let Some(order) = c
            .queue
            .iter()
            .find(|o| zoning::matches_site(o.item, site))
            .copied()
    {
        zoning::pause(w, site.id, order);
    } else if let Some(order) =
        c.queue.iter().copied().find(
            |o| matches!(o.item, ProductionItem::RepairDistrict(id) if repair_ids.contains(&id)),
        )
    {
        // Non-repeatable repairs have a progress account without a zoning
        // entry. JustRemoveDistrict leaves that account intact.
        queue::suspend(w, d.city, order);
    }
    queue::retain_orders(w, d.city, keep)
}

fn remove(r: &CompiledRules, w: &mut WorldMut<'_>, d: District) -> bool {
    let id = d.id;
    let def = r.district(d.kind);
    let linked = |kind| d.kind == kind || def.replaces == Some(kind);
    let owner = w.state().cities().get(d.city).unwrap().owner;
    abort_missions(r, w, d.city, id);
    let city = w.state().cities().get(d.city).unwrap();
    let mut affected = c6_core::BitMask128::default();
    // Districts::RemoveDistrict destroys completed buildings by location.
    // OnDistrictRemoved separately erases construction at that plot and
    // every account with this exact prerequisite, even in another
    // Neighborhood. Keep commissioned buildings and their works elsewhere.
    let mut dependent = c6_core::BitMask128::default();
    for b in &r.buildings {
        if linked(b.district) && city.building_plot(b.kind).is_none_or(|p| p == d.plot) {
            affected.insert(b.kind.index());
        }
        if d.completed && b.district == d.kind {
            dependent.insert(b.kind.index());
        }
    }
    if !dependent.is_empty() {
        w.edit_city(d.city, |c| {
            // JustRemoveBuilding also zeroes the seeded repair progress
            // of a surviving building in another instance of this type.
            for i in c.pillaged_buildings.iter_ones() {
                if dependent.contains(i) {
                    c.full_cost_repairs.insert(i);
                }
            }
            c.repair_plots
                .retain(|&(k, _)| !dependent.contains(k.index()));
            c.building_plots.retain(|&(k, _)| {
                c.buildings.contains(k.index()) || !dependent.contains(k.index())
            });
        });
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
            crate::progression::government::remove_building(r, w, d.city, building.kind);
            w.edit_works(d.city, |works| {
                works.retain(|work| {
                    work.slot.venue != crate::state::works::Venue::Building(building.kind)
                })
            });
        }
    }
    let keep = |o: &crate::state::ProductionOrder| match o.item {
        ProductionItem::District { plot, .. } => plot != d.plot,
        ProductionItem::RepairDistrict(site) => site != id,
        ProductionItem::Building(b) | ProductionItem::RepairBuilding(b) => {
            !affected.contains(b.index()) && !dependent.contains(b.index())
        }
        _ => true,
    };
    let changed = queue::retain_orders(w, d.city, keep);
    w.remove_district(id);
    super::building_policies::refresh(r, w, d.city);
    if d.completed {
        super::site_supply_changed(r, w, d.plot);
        district_cost::refresh_all(r, w, owner);
        changed
    } else {
        district_cost::refresh_type(r, w, owner, d.kind);
        // BuildQueue::RemoveDistrict destroys the specified site and
        // then also runs JustRemoveDistrict on its type.
        let popped = remove_orders(r, w, d);
        changed || popped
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
                abort.push((player, i, spy.unwrap().citizen, job.mission));
            }
        }
    }
    for (player, i, citizen, mission) in abort {
        let mission = if matches!(mission, Mission::GuardDistrict(_)) {
            Mission::Counterspy
        } else {
            mission
        };
        w.spy_notice(
            player,
            city,
            crate::state::espionage::NoticeKind::Aborted { citizen, mission },
        );
        w.edit_spies(player, |spies| {
            if let Some(spy) = spies[i].as_mut() {
                // AbortMission also resets the pending escape and its loot.
                spy.escape = None;
                if let Some(station) = spy.station.as_mut() {
                    station.assignment = None;
                }
            }
        });
    }
}
