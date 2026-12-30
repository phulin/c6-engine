//! Structural damage from river floods and espionage.
mod accidents;
mod reports;
pub use reports::{DisasterNotice, current_affected_cities};
mod damage;
mod events;
#[cfg(test)]
pub(crate) use events::{apply_at, resolve_at};
mod one_off;
#[cfg(test)]
pub(crate) use one_off::{resume as resume_fires, spread_fire};
#[cfg(test)]
pub(crate) use weather::{
    footprint, resume as resume_weather, resume_with_wind, start_at as start_weather_at,
    wind_options,
};
mod weather;
use crate::WorldMut;
use crate::economy::queue::prioritize_repair;
use c6_core::{DistrictId, PlotId};
use c6_rules::{CompiledRules, DistrictRole, GovernorPromotion};
pub(crate) use events::advance;
pub(crate) use weather::drought_penalty;

pub(crate) fn pillage_district(rules: &CompiledRules, world: &mut WorldMut<'_>, id: DistrictId) {
    let Some(d) = world.state().districts().get(id) else {
        return;
    };
    let def = rules.district(d.kind);
    if !d.completed || def.role == DistrictRole::Center {
        return;
    }
    let (city, kind, pillaged, plot) = (d.city, d.kind, d.pillaged, d.plot);
    for b in &rules.buildings {
        if b.pillageable
            && (b.district == kind || def.replaces == Some(b.district))
            && world
                .state()
                .cities()
                .get(city)
                .and_then(|c| c.building_plot(b.kind))
                .is_none_or(|site| site == plot)
        {
            crate::progression::government::pillage_building(rules, world, city, b.kind);
        }
    }
    if !pillaged {
        world.edit_district(id, |d| d.pillaged = true);
        crate::economy::site_supply_changed(rules, world, plot);
        prioritize_repair(rules, world, city, id);
    }
}

pub(crate) fn damage_structures(rules: &CompiledRules, world: &mut WorldMut<'_>, plot: PlotId) {
    let board = world.state().board();
    let Some(city) = board
        .city_owner(plot)
        .and_then(|id| world.state().cities().get(id))
    else {
        return;
    };
    if board.owner(plot).is_none()
        || world.state().players().get(city.owner).is_some_and(|p| {
            p.has_established_promotion(city.id, GovernorPromotion::ReinforcedMaterials)
        })
    {
        return;
    }
    if board.improvement(plot).is_some() {
        world.damage_improvement(plot);
        crate::economy::site_supply_changed(rules, world, plot);
    } else if let Some(id) = board.district(plot)
        && board.wonder_site(plot).is_none()
    {
        pillage_district(rules, world, id);
    }
}

pub(crate) fn breach_dam(rules: &CompiledRules, world: &mut WorldMut<'_>, id: DistrictId) {
    let Some(d) = world.state().districts().get(id) else {
        return;
    };
    let (plot, city) = (d.plot, d.city);
    // The spy directly breaches the Dam even if its city is protected from flooding.
    world.edit_district(id, |d| d.pillaged = true);
    crate::economy::site_supply_changed(rules, world, plot);
    prioritize_repair(rules, world, city, id);
    // SpyBreachDam follows every river edge at the Dam, even a tributary
    // whose floodplain starts farther away. DamageAllStructures walks each
    // river's own floodplain list, in order, including shared banks.
    let s = world.state();
    let affected: Vec<_> = s
        .climate()
        .disasters
        .rivers
        .iter()
        .filter(|river| river.banks.contains(&plot))
        .flat_map(|river| events::floodplains(s, river))
        .collect();
    for plot in affected {
        damage_structures(rules, world, plot);
    }
}
