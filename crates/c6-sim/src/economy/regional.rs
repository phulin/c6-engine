//! Regional effects use distance from the source district to the recipient
//! city center. Power is checked in the source city. Yield bonuses attached
//! to a particular building apply only in its host city.
use crate::modifiers::{self, EvalContext};
use c6_core::Yields;
use c6_rules::{
    BuildingDef, Channel, CompiledRules, GovernorPromotion as Promotion, RegionalBuilding,
    RegionalGroup as Group, TargetKind, great_people::actions::Legacy,
};
use c6_state::{City, District, GameState};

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

fn sources(
    r: &CompiledRules,
    s: &GameState,
    dest: &City,
    entertainment: bool,
    mut visit: impl FnMut(&City, &BuildingDef, &RegionalBuilding, Option<&District>),
) {
    let Some(p) = s.players().get(dest.owner) else {
        return;
    };
    for source in p.cities.iter().filter_map(|&id| s.cities().get(id)) {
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
            if !entertainment && b.yields == Yields::ZERO && b.plant.is_none() {
                continue;
            }
            let district = source
                .districts
                .iter()
                .filter_map(|&id| s.districts().get(id))
                .find(|d| d.kind == b.district || r.district(d.kind).replaces == Some(b.district));
            if let Some(d) = district {
                if !d.completed
                    || d.pillaged
                    || s.board().geometry().distance(d.plot, dest.plot)
                        > u32::from(regional.range) + extra_range(s, source.owner, d)
                {
                    continue;
                }
            } else if source.id != dest.id {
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
        if b.powered_amenities != 0 && city.fully_powered(r) {
            n += b.powered_amenities;
        }
        let entry = &mut best[regional.group as usize];
        *entry = (*entry).max(n);
    });
    best.iter().sum()
}

pub(super) fn yields(r: &CompiledRules, s: &GameState, dest: &City, plant_copy: i32) -> Yields {
    let Some(owner) = s.players().get(dest.owner) else {
        return Yields::ZERO;
    };
    let mut best = [Yields::ZERO; Group::COUNT];
    let stack = owner.has_established_promotion(dest.id, Promotion::VerticalIntegration);
    sources(r, s, dest, false, |source, b, regional, d| {
        let mut y = b.yields;
        if regional.powered_yields.production > 0 && source.fully_powered(r) {
            y += regional.powered_yields;
            y.production += 100
                * modifiers::sum_i32(
                    r,
                    s,
                    TargetKind::City,
                    Channel::PoweredRegionalProduction,
                    &EvalContext::for_city(dest.owner, dest.id),
                );
        }
        if source.id == dest.id {
            // Only the host gets GetYieldChange. Its result competes
            // against incoming power plants before applying stacking.
            if b.district_copy.is_some() {
                y.production += plant_copy;
            }
            if b.plant.is_some()
                && owner.has_established_promotion(dest.id, Promotion::Industrialist)
            {
                y.production += 200;
            }
            if matches!(regional.group, Group::Factory | Group::ElectronicsFactory)
                && owner
                    .gp_bonuses
                    .contains(Legacy::FactoryProduction as usize)
            {
                y.production += 200;
            }
        }
        y.production += 100 * d.map_or(0, |d| i32::from(d.extra_regional_production));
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
