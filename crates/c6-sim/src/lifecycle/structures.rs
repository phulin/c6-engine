//! XP2 city transfers rebuild the new owner's districts and buildings from
//! completed sites, retaining each surviving site's damage and original price.
use crate::WorldMut;
use crate::state::{Player, PlayerKind, works::Work};
use c6_core::{BuildingKind, CityId, DistrictKind, PlayerId};
use c6_rules::{CompiledRules, DistrictRole};

fn acquired_kind(rules: &CompiledRules, p: &Player, kind: DistrictKind) -> Option<DistrictKind> {
    let d = rules.district(kind);
    if d.removed_on_capture {
        return None;
    }
    let leader = rules.leader(p.leader);
    if d.unique && !p.unique_districts.contains(kind.index()) {
        // An unavailable foreign district falls back to its base only
        // when the recipient can build the base itself.
        let base = d.replaces?;
        return leader
            .is_none_or(|l| l.district(base) == base)
            .then_some(base);
    }
    Some(leader.map_or(kind, |l| l.district(kind)))
}

fn districts(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let owner = c.owner;
    let mut discarded = Vec::new();
    let mut kept = c6_core::BitMask64::EMPTY;
    for id in c.districts.clone() {
        let Some(d) = w.state().districts().get(id).copied() else {
            continue;
        };
        if rules.district(d.kind).role == DistrictRole::Center {
            // Transfer creates a new center through Placement::Set.
            // Only its defense damage is copied, unlike the other sites.
            w.forget_district_grants(id);
            crate::economy::routes::automatic(rules, w, owner, d.plot);
            w.edit_district(id, |d| {
                d.pillaged = false;
                d.construction_cost = 0;
                d.suspended_progress = 0;
                d.suspended_fraction = 0;
            });
            continue;
        }
        let replacement = w
            .state()
            .players()
            .get(owner)
            .filter(|_| d.completed)
            .and_then(|p| acquired_kind(rules, p, d.kind))
            .filter(|&kind| rules.district(kind).repeatable || !kept.contains(kind.index()));
        if let Some(kind) = replacement {
            crate::progression::archaeology::district_completed(rules, w, owner, d.plot);
            // GameSummary counts SetComplete even when original construction
            // is false. Transfer restores pillage after this signal.
            if rules.district(kind).specialty {
                w.player_mut(owner).unwrap().record_specialty_district();
            }
            kept.insert(kind.index());
            w.forget_district_grants(id);
            if !d.pillaged && rules.district(kind).role == DistrictRole::Canal {
                w.mark_adjacent_cities_navigable(d.plot);
            }
            // Restoration calls SetPillaged(false) for undamaged districts.
            if !d.pillaged && w.state().fallout(d.plot) > 0 {
                w.set_fallout(d.plot, 0);
            }
            w.edit_district(id, |d| {
                // Manager::Transfer creates the recipient's district before
                // SetDamage clamps the old damage to its new capacity. An
                // Industrial Zone can gain or lose its entire garrison here.
                let damage = d.max_hp - d.hp;
                d.kind = kind;
                d.max_hp = crate::economy::defenses::district_garrison(rules.district(kind));
                d.hp = (d.max_hp - damage).clamp(0, d.max_hp);
                if d.max_hp == 0 {
                    d.outer_hp = 0;
                    d.outer_max_hp = 0;
                }
                // Transfer copies cost, damage and pillage state. Tesla
                // and Paxton adjusted the original district instance.
                // Each surviving building attaches once to the new district,
                // even when the transfer immediately replays its pillage.
                d.repair_air_slots = 0;
                d.extra_regional_range = 0;
                d.extra_regional_production = 0;
                d.extra_regional_entertainment = 0;
                d.suspended_progress = 0;
                d.suspended_fraction = 0;
                d.strikes_remaining = 0;
            });
        } else {
            discarded.push(id);
        }
    }
    w.discard_transferred_districts(city, &discarded);
    crate::economy::building_policies::transfer(rules, w, city);
    transferred_requirements(rules, w, city);
}

// Each restored district fires construction before receiving its old damage.
// SetPillaged suppresses the pillage signal during transfer. Only the final
// construction can therefore leave a stale requirement. City religion is restored
// later. Only already attached player effects see that construction.
fn transferred_requirements(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    use c6_rules::{ModifierSource, Predicate};
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    if c.wonder_districts
        .iter()
        .any(|&(before, _)| before == c.districts.len())
    {
        return;
    }
    let Some(last) = c.districts.last().and_then(|&id| s.districts().get(id)) else {
        return;
    };
    if !last.pillaged || !rules.district(last.kind).specialty {
        return;
    }
    let threshold = 1 + c
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .filter(|d| d.completed && !d.pillaged && rules.district(d.kind).specialty)
        .count() as u8;
    let owner = c.owner;
    let restored = rules.district(last.kind);
    let mut bonuses = Vec::new();
    for channel in [
        c6_rules::Channel::Amenities,
        c6_rules::Channel::GrowthPercent,
    ] {
        for m in rules
            .modifiers
            .candidates(c6_rules::TargetKind::City, channel, None)
        {
            if let Some((district, minor)) = crate::modifiers::district_bonus(m)
                && (last.kind == district || restored.replaces == Some(district))
                && s.has_city_state_bonus(owner, minor)
            {
                bonuses.push(minor);
            }
        }
    }
    let mut p = w.player_mut(owner).unwrap();
    for minor in bonuses {
        p.retain_district_bonus(city, minor);
    }
    let requires = |m: &c6_rules::ModifierDef| matches!(m.predicate, Predicate::SpecialtyDistricts(n) if n == threshold);
    let government = p.government;
    if government.is_some() && rules.government(government).modifiers.iter().any(requires) {
        p.retain_specialty_requirement(city, ModifierSource::Government(government), threshold);
    }
    for i in 0..p.active_policies.len() {
        let card = p.active_policies[i];
        if p.has_policy_effects(card) && rules.policy(card).modifiers.iter().any(requires) {
            p.retain_specialty_requirement(city, ModifierSource::Policy(card), threshold);
        }
    }
}

fn building(
    rules: &CompiledRules,
    w: &WorldMut<'_>,
    city: CityId,
    kind: BuildingKind,
) -> Option<BuildingKind> {
    let state = w.state();
    let c = state.cities().get(city)?;
    let p = state.players().get(c.owner)?;
    let def = rules.building(kind);
    let base = def.replaces.unwrap_or(kind);
    let replacement = rules.leader(p.leader).map_or(base, |l| l.building(base));
    (!rules.building(replacement).unique || p.unique_buildings.contains(replacement.index()))
        .then_some(replacement)
}

fn relocate(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    from: CityId,
    building: BuildingKind,
    targets: &[CityId],
) {
    let Some(c) = w.state().cities().get(from) else {
        return;
    };
    if !c
        .works
        .iter()
        .any(|work| work.slot.venue == crate::state::works::Venue::Building(building))
    {
        return;
    }
    let mut moving = Vec::<Work>::new();
    w.edit_works(from, |works| {
        works.retain(|work| {
            if work.slot.venue != crate::state::works::Venue::Building(building) {
                return true;
            }
            moving.push(*work);
            false
        })
    });
    moving.sort_unstable_by_key(|work| work.slot.index);
    for mut work in moving {
        if let Some(slot) = targets.iter().find_map(|&id| {
            crate::progression::works::vacancy(rules, w.state(), w.state().cities().get(id)?, work)
        }) {
            work.slot = slot;
            w.edit_works(slot.city, |works| works.push(work));
            crate::progression::works::inspire_if_themed(rules, w, slot);
        }
    }
}

/// Manager::MoveCapital preserves both cities, moving only the Palace
/// collection and the player's capital designations.
pub(crate) fn move_capital(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, to: CityId) {
    let Some(p) = w.state().players().get(owner) else {
        return;
    };
    let from = p.capital;
    if from == to
        || w.state().cities().get(from).is_none()
        || w.state().cities().get(to).is_none_or(|c| c.owner != owner)
    {
        return;
    }
    let Some(palace) = r.buildings.iter().find(|b| b.palace).map(|b| b.kind) else {
        return;
    };
    // MoveCapital destroys the old Palace but only relocates its site.
    crate::diplomacy::agendas::structure(r, w, from);
    w.remove_city_building(from, palace);
    w.add_city_building(to, palace);
    w.edit_city(to, |c| {
        c.building_plots.push((palace, c.plot));
        c.venues.push(crate::state::works::Venue::Building(palace));
    });
    relocate(r, w, from, palace, &[to]);

    // The native governor lookup uses the former capital, not the destination.
    let foreign: Vec<_> = w
        .state()
        .players()
        .iter()
        .filter_map(|(id, p)| {
            (id != owner
                && p.kind == PlayerKind::Major
                && p.alive
                && p.governor_assignments.contains(&from))
            .then_some(id)
        })
        .collect();
    for player in foreign {
        w.unassign_governor(player, from);
    }
    w.relocate_original_capital(owner, to);
}

fn palaces(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    old: PlayerId,
    recipient: PlayerId,
    lost_capital: bool,
) {
    let Some(palace) = rules.buildings.iter().find(|b| b.palace).map(|b| b.kind) else {
        return;
    };
    w.clear_building_location(city, palace);
    for pid in [old, recipient] {
        let Some(p) = w.state().players().get(pid) else {
            continue;
        };
        let capital = p.capital;
        if p.alive
            && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState)
            && w.state()
                .cities()
                .get(capital)
                .is_some_and(|c| !c.has_building(palace))
        {
            crate::economy::create_building(rules, w, capital, palace);
        }
        if pid == old && lost_capital {
            relocate(rules, w, city, palace, &[capital]);
        }
    }
}

pub(super) fn transfer(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    old: PlayerId,
    lost_capital: bool,
) {
    districts(rules, w, city);
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let owner = c.owner;
    let buildings = c.buildings;
    // Transfer restores the internal district under each actual wonder.
    // SetPillaged(false) clears fallout even for a pillaged building.
    for plot in c.territory.clone() {
        let Some(kind) = w.state().board().wonder(plot) else {
            continue;
        };
        if w.state().fallout(plot) > 0 {
            w.set_fallout(plot, 0);
        }
        // Both map effects attach on construction before transfer replays
        // pillage. Neither rolls back the changes on removal.
        if rules.wonder(kind).bridge {
            crate::economy::wonders::bridge_approaches(rules, w, plot);
        }
    }
    let c = w.state().cities().get(city).unwrap();
    if let Some(plot) = c.territory.iter().copied().find(|&p| {
        w.state()
            .board()
            .wonder(p)
            .is_some_and(|k| rules.wonder(k).canal)
    }) {
        crate::economy::wonder_construction::complete_connections(rules, w, city, plot);
    }
    palaces(rules, w, city, old, owner, lost_capital);
    for i in buildings.iter_ones() {
        let def = &rules.buildings[i];
        if def.palace {
            continue;
        }
        let kind = def.kind;
        let c = w.state().cities().get(city).unwrap();
        let district = def.district;
        // Only the civilization-specific substitution branch redistributes
        // works. Capture removal and missing districts just clear locations.
        if rules.district(district).removed_on_capture
            || !c.districts.iter().any(|&id| {
                w.state().districts().get(id).is_some_and(|d| {
                    d.completed
                        && (d.kind == district || rules.district(d.kind).replaces == Some(district))
                })
            })
        {
            w.clear_building_location(city, kind);
            continue;
        }
        let replacement = building(rules, w, city, kind);
        if replacement == Some(kind) {
            if def.blocks_coastal_flooding {
                // Transfer calls OnConstructionComplete even for a damaged
                // barrier, then replays SetPillaged against the new territory.
                crate::climate::coast::clear_floods(w, city);
                let c = w.state().cities().get(city).unwrap();
                if c.pillaged_buildings.contains(i) {
                    let cost = |item| {
                        crate::economy::city_production_cost_hundredths(rules, w.state(), c, item)
                    };
                    let credit = cost(crate::state::ProductionItem::Building(kind))
                        - cost(crate::state::ProductionItem::RepairBuilding(kind));
                    w.edit_city(city, |c| c.barrier_repair_credit = Some((kind, credit)));
                }
            }
            continue;
        }
        let c = w.state().cities().get(city).unwrap();
        let plot = c.building_plot(kind);
        let era = c
            .building_eras
            .iter()
            .find_map(|&(k, era)| (k == kind).then_some(era));
        w.clear_building_location(city, kind);
        if let Some(replacement) = replacement {
            w.add_city_building(city, replacement);
            w.edit_city(city, |c| {
                if let Some(plot) = plot {
                    c.building_plots.push((replacement, plot));
                }
                // SetEraCreated uses the old building's era, even when
                // the replacement is newer. Ancient is stored implicitly.
                c.building_eras.retain(|&(k, _)| k != replacement);
                if let Some(era) = era {
                    c.building_eras.push((replacement, era));
                }
                if rules.building(replacement).work_slots > 0 {
                    c.venues
                        .push(crate::state::works::Venue::Building(replacement));
                }
            });
        }
        if w.state()
            .cities()
            .get(city)
            .is_some_and(|c| !c.works.is_empty())
        {
            let targets = w
                .state()
                .players()
                .get(owner)
                .map(|p| p.cities_in_slot_order().collect::<Vec<_>>())
                .unwrap_or_default();
            relocate(rules, w, city, kind, &targets);
        }
    }
    crate::progression::boosts::restored(rules, w, city);
}
