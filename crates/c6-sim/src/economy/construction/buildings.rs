//! Ordinary buildings acquire a host plot on first activation, separately
//! from their progress account. Completion, suspension and repairs keep it.
use super::{CityId, CompiledRules, GameState, PlotId, ProductionItem, WorldMut};
use crate::state::{City, Player};
use c6_core::BuildingKind;

pub(in crate::economy) fn district<'a>(
    r: &CompiledRules,
    s: &'a GameState,
    c: &City,
    k: BuildingKind,
) -> Option<&'a crate::state::District> {
    let site = c.building_plot(k);
    let required = r.building(k).district;
    c.districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| {
            d.completed
                && site.is_none_or(|p| p == d.plot)
                && (d.kind == required || r.district(d.kind).replaces == Some(required))
        })
}

fn host(r: &CompiledRules, s: &GameState, c: &City, k: BuildingKind) -> Option<PlotId> {
    district(r, s, c, k).map(|d| d.plot)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Check {
    Order,
    Independence,
    Forecast,
    GreatPerson,
}

/// CanConstruct reports delayed prerequisites separately from a permanent
/// failure. A preview never authorizes queueing or purchasing.
pub fn forecast_building(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    kind: BuildingKind,
) -> Option<ProductionItem> {
    checked_item(rules, state, city, kind, Check::Forecast)
}

pub(super) fn checked_item(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    kind: BuildingKind,
    mode: Check,
) -> Option<ProductionItem> {
    let player = state.players().get(city.owner)?;
    rules.buildings.get(kind.index())?;
    let repair = city.has_building(kind);
    check(rules, state, city, player, kind, repair, mode).ok()?;
    Some(if repair {
        ProductionItem::RepairBuilding(kind)
    } else {
        ProductionItem::Building(kind)
    })
}

pub(super) fn check(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    kind: BuildingKind,
    repair: bool,
    mode: Check,
) -> Result<(), &'static str> {
    let def = rules
        .buildings
        .get(kind.index())
        .filter(|_| rules.content.building_enabled(kind))
        .ok_or("unknown building")?;
    let leader = rules.leader(player.leader);
    if super::super::congress::banned(rules, state, player.id, kind) {
        return Err("building banned by Congress");
    }
    if def.palace || def.cost <= 0 {
        return Err("building cannot be constructed");
    }
    if leader.is_some_and(|l| l.building(kind) != kind) {
        return Err("replaced by civilization unique");
    }
    if def.unique && !player.unique_buildings.contains(kind.index()) {
        return Err("unique building unavailable");
    }
    if !repair {
        if city.has_building(kind) {
            return Err("building already constructed");
        }
        // Completed exclusions precede the invested-building shortcut.
        if def.excludes.iter().any(|&other| {
            city.has_building(other) || leader.is_some_and(|l| city.has_building(l.building(other)))
        }) {
            return Err("mutually exclusive building");
        }
    }
    let invested = city.building_plot(kind).is_some()
        && city
            .queue
            .iter()
            .chain(&city.suspended)
            .any(|o| o.item == ProductionItem::Building(kind) && o.has_progress());
    if mode == Check::Forecast {
        // CanConstruct treats a flooded existing building as AlreadyExists,
        // even when ignoring prerequisites to preview future construction.
        if repair
            && host(rules, state, city, kind).is_some_and(|plot| state.board().is_flooded(plot))
        {
            return Err("building flooded");
        }
        // Outer defenses are a hard prerequisite even during lookahead.
        if def
            .prereq_building
            .is_some_and(|b| rules.building(b).outer_defense_hp > 0 && !city.has_building(b))
        {
            return Err("missing outer defenses");
        }
    } else {
        // GrantFreeBuildingIgnore bypasses unlocks and building prerequisites,
        // including walls. It still needs the actual district to be available.
        let ignore_building_prereq = matches!(mode, Check::Independence | Check::GreatPerson);
        let has_building = |b| {
            city.has_operating_building(b)
                || leader.is_some_and(|l| city.has_operating_building(l.building(b)))
        };
        if mode != Check::GreatPerson && def.prereq_tech.is_some_and(|t| !player.has_tech(t)) {
            return Err("missing prerequisite technology");
        }
        if mode != Check::GreatPerson && def.prereq_civic.is_some_and(|k| !player.has_civic(k)) {
            return Err("missing prerequisite civic");
        }
        if !ignore_building_prereq
            && def
                .prereq_building
                .is_some_and(|b| rules.building(b).outer_defense_hp > 0)
            && super::super::defenses::damage(state, city) > 0
        {
            return Err("damaged outer defenses");
        }
        // Before investment XP2 tests the first district, all instances
        // for pillage and any instance for fallout. With progress, or when
        // repairing, it checks the actual host instead.
        let districts = || {
            city.districts
                .iter()
                .filter_map(|&id| state.districts().get(id))
                .filter(|d| {
                    d.kind == def.district || rules.district(d.kind).replaces == Some(def.district)
                })
        };
        let unavailable = if repair || invested {
            let plot = city
                .building_plot(kind)
                .or_else(|| host(rules, state, city, kind))
                .ok_or("missing required district")?;
            state
                .board()
                .district(plot)
                .and_then(|id| state.districts().get(id))
                .is_none_or(|d| d.city != city.id || d.pillaged || (repair && !d.completed))
                || state.fallout(plot) > 0
                || state.board().is_flooded(plot)
                || super::super::wonder_sites::occupied(rules, state, city.owner, plot)
        } else {
            let first = districts().next().ok_or("missing required district")?;
            !first.completed
                || districts().all(|d| d.pillaged)
                || districts().any(|d| state.fallout(d.plot) > 0)
                || state.board().is_flooded(first.plot)
                || super::super::wonder_sites::occupied(rules, state, city.owner, first.plot)
        };
        if unavailable {
            return Err("required district unavailable");
        }
        if invested {
            if mode != Check::GreatPerson
                && def
                    .prereq_building
                    .into_iter()
                    .chain(def.alternative_prereqs.iter().copied())
                    .any(|b| {
                        city.pillaged_buildings
                            .contains(leader.map_or(b, |l| l.building(b)).index())
                    })
            {
                return Err("prerequisite building pillaged");
            }
            return Ok(());
        }
        if !ignore_building_prereq
            && def.prereq_building.is_some_and(|b| {
                !has_building(b) && !def.alternative_prereqs.iter().copied().any(has_building)
            })
        {
            return Err("missing prerequisite building");
        }
    }
    // CanConstruct exits here on an existing, repairable building. A
    // changed religion or lower government tier cannot prevent repair.
    if repair {
        return city
            .pillaged_buildings
            .contains(kind.index())
            .then_some(())
            .ok_or("building is not pillaged");
    }

    let city_id = city.id;
    if def.requires_adjacent_river && !state.board().has_any_river(city.plot) {
        return Err("city must be adjacent to a river");
    }
    // BuildQueue checks the player's Steel grant. A Free City's inherited
    // capacity is used by Combat, but does not block new wall orders.
    if def.defense > 0
        && rules
            .urban_defenses
            .is_some_and(|(tech, _)| player.has_tech(tech))
    {
        return Err("urban defenses replace walls");
    }
    if def.blocks_coastal_flooding
        && !city.territory.iter().any(|&p| {
            state.board().lowland(p).is_some()
                && !state.board().is_submerged(p)
                && state.board().city_owner(p) == Some(city_id)
        })
    {
        return Err("no remaining coastal lowland");
    }
    if def.government_tier
        > rules
            .governments
            .get(player.government.index())
            .map_or(0, |g| g.tier)
    {
        return Err("higher government tier required");
    }
    // The invested-site shortcut also precedes IsEnabledByReligion
    // when previewing construction. Conversion cannot revoke that work.
    if def.worship && !invested {
        let worship = city
            .majority_religion()
            .and_then(|id| state.religions().get(id))
            .and_then(|rel| rel.worship)
            .and_then(|id| rules.belief(id).worship_building);
        if worship != Some(kind)
            || city
                .buildings
                .iter_ones()
                .any(|i| rules.buildings[i].worship)
        {
            return Err("worship building unavailable for this religion");
        }
    }

    Ok(())
}

/// PreCreateBuilding removes any mutually exclusive construction already
/// started at the same location. An unplaced future order is not a site.
pub(in crate::economy) fn place(w: &mut WorldMut<'_>, id: CityId, kind: BuildingKind) -> bool {
    place_at(w, id, kind, None)
}

pub(in crate::economy) fn place_at(
    w: &mut WorldMut<'_>,
    id: CityId,
    kind: BuildingKind,
    request: Option<PlotId>,
) -> bool {
    let r = w.rules();
    let s = w.state();
    let Some(c) = s.cities().get(id) else {
        return false;
    };
    if c.construction_plot(kind).is_some() {
        return false;
    }
    // An implicit location uses the first prerequisite district, even
    // when repairing a building commissioned at another instance.
    let required = r.building(kind).district;
    let Some(plot) = request.or_else(|| {
        c.districts
            .iter()
            .filter_map(|&id| s.districts().get(id))
            .find(|d| {
                d.completed && (d.kind == required || r.district(d.kind).replaces == Some(required))
            })
            .map(|d| d.plot)
    }) else {
        return false;
    };
    let def = r.building(kind);
    let old = c.building_plots.iter().find_map(|&(other, site)| {
        let b = r.building(other);
        (site == plot
            && !c.has_building(other)
            && (def.excludes.contains(&b.replaces.unwrap_or(other))
                || def.excludes.contains(&other)
                || (def.worship && b.worship)))
            .then_some(other)
    });
    w.edit_city(id, |c| {
        if let Some(other) = old {
            c.building_plots.retain(|&(k, _)| k != other);
        }
        if c.has_building(kind) {
            c.repair_plots.push((kind, plot));
        } else {
            c.building_plots.push((kind, plot));
        }
    });
    old.is_some_and(|other| {
        super::queue::retain_orders(w, id, |o| o.item != ProductionItem::Building(other))
    })
}
