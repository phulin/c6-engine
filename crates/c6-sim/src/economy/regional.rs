//! Regional effects use distance from the source district to the recipient
//! city center. Power is checked in the source city. Yield bonuses attached
//! to a particular building apply only in its host city.
use crate::modifiers::Evaluation;
use crate::state::{City, District, GameState};
use c6_core::{CityId, Yields};
use c6_rules::{
    BuildingDef, Channel, CompiledRules, GovernorPromotion as Promotion, RegionalBuilding,
    RegionalGroup as Group, TargetKind, great_people::actions::Legacy,
};

/// XP2's range grant attaches to the Industrial Zone, Entertainment Complex
/// and Water Park families, the sources of all regional buildings and plants.
pub(super) fn extra_range(s: &GameState, owner: c6_core::PlayerId, d: &District) -> u32 {
    u32::from(d.extra_regional_range)
        + if s.has_city_state_bonus(owner, c6_rules::CityState::MexicoCity) {
            3
        } else {
            0
        }
}

/// A powered building can switch on or off without changing its reach.
/// Keep pillaged buildings in the footprint until they are removed.
pub(crate) fn recipients(r: &CompiledRules, s: &GameState, city: &City) -> Vec<CityId> {
    let mut ids = Vec::new();
    for i in city.buildings.iter_ones() {
        let b = &r.buildings[i];
        let Some(regional) = &b.regional else {
            continue;
        };
        let Some(d) = super::construction::buildings::district(r, s, city, b.kind) else {
            if city.building_plot(b.kind).is_none() {
                ids.push(city.id);
            }
            continue;
        };
        let radius = u32::from(regional.range) + extra_range(s, city.owner, d);
        for &id in &s.players().get(city.owner).unwrap().cities {
            if s.cities()
                .get(id)
                .is_some_and(|dest| s.board().geometry().distance(d.plot, dest.plot) <= radius)
            {
                ids.push(id);
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn sources(
    r: &CompiledRules,
    s: &GameState,
    dest: &City,
    entertainment: bool,
    mut visit: impl FnMut(&City, &BuildingDef, &RegionalBuilding, Option<&District>),
) {
    for source in s.derived().providers[dest.id.index()]
        .iter()
        .filter_map(|&id| s.cities().get(id))
    {
        for i in source.buildings.iter_ones() {
            let b = &r.buildings[i];
            let Some(regional) = &b.regional else {
                continue;
            };
            if source.pillaged_buildings.contains(i)
                || (entertainment && b.amenities == 0 && b.powered_amenities == 0)
            {
                continue;
            }
            if !entertainment
                && b.yields == Yields::ZERO
                && b.plant.is_none()
                && (source.id != dest.id
                    || super::yields::buildings::feature_yields(r, s, source, b) == Yields::ZERO)
            {
                continue;
            }
            let district = super::construction::buildings::district(r, s, source, b.kind);
            if let Some(d) = district {
                if s.board().geometry().distance(d.plot, dest.plot)
                    > u32::from(regional.range) + extra_range(s, source.owner, d)
                {
                    continue;
                }
            } else if source.id != dest.id || source.building_plot(b.kind).is_some() {
                continue;
            }
            visit(source, b, regional, district);
        }
    }
}

pub(super) fn amenities(r: &CompiledRules, s: &GameState, dest: &City) -> i32 {
    let mut best = [0; Group::COUNT];
    sources(r, s, dest, true, |city, b, regional, d| {
        let mut n = b.amenities + d.map_or(0, |d| i32::from(d.extra_regional_entertainment));
        if b.powered_amenities != 0 && super::power::fully_powered(r, s, city) {
            n += b.powered_amenities;
        }
        let entry = &mut best[regional.group as usize];
        *entry = (*entry).max(n);
    });
    best.iter().sum()
}

pub(crate) fn yields(r: &CompiledRules, s: &GameState, dest: &City, plant_copy: i32) -> Yields {
    let Some(owner) = s.players().get(dest.owner) else {
        return Yields::ZERO;
    };
    let mut best = [Yields::ZERO; Group::COUNT];
    let stack = owner.has_established_promotion(dest.id, Promotion::VerticalIntegration);
    sources(r, s, dest, false, |source, b, regional, d| {
        let local = source.id == dest.id;
        let powered =
            regional.powered_yields != Yields::ZERO && super::power::fully_powered(r, s, source);
        let mut y = output(r, s, dest, b, d, local, powered);
        if local && b.district_copy.is_some() {
            y.production += plant_copy;
        }
        let entry = &mut best[regional.group as usize];
        entry.production = if stack {
            entry.production + y.production
        } else {
            entry.production.max(y.production)
        };
        entry.science = entry.science.max(y.science);
        entry.culture = entry.culture.max(y.culture);
        entry.gold = entry.gold.max(y.gold);
        entry.food = entry.food.max(y.food);
        entry.faith = entry.faith.max(y.faith);
    });
    best.into_iter().fold(Yields::ZERO, |sum, y| sum + y)
}

/// One source's yield before resolving overlapping regional effects.
pub(super) fn output(
    r: &CompiledRules,
    s: &GameState,
    dest: &City,
    b: &BuildingDef,
    d: Option<&District>,
    local: bool,
    powered: bool,
) -> Yields {
    let regional = b.regional.as_ref().unwrap();
    let mut y = b.yields;
    if regional.powered_yields.production > 0 && powered {
        y += regional.powered_yields;
        y.production += 100
            * Evaluation::for_city(r, s, dest.owner, dest.id)
                .sum_i32(TargetKind::City, Channel::PoweredRegionalProduction);
    }
    if local {
        y += super::yields::buildings::local_changes(r, s, dest, b);
        y += super::yields::buildings::feature_yields(r, s, dest, b);
        // Only the host gets GetYieldChange. Its result competes
        // against incoming power plants before applying stacking.
        let owner = s.players().get(dest.owner).unwrap();
        if b.plant.is_some() && owner.has_established_promotion(dest.id, Promotion::Industrialist) {
            y.production += 200;
        }
        if matches!(regional.group, Group::Factory | Group::ElectronicsFactory) {
            for legacy in [
                Legacy::FactoryProduction,
                Legacy::AdditionalFactoryProduction,
            ] {
                if dest.building_legacies.contains(legacy as usize) {
                    y.production += 200;
                }
            }
        }
    }
    y.production += 100 * d.map_or(0, |d| i32::from(d.extra_regional_production));
    y
}
