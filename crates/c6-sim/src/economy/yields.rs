//! Recurring yields, housing, amenities, district adjacency and citizen assignment.

use super::trade;
use crate::modifiers::{self, EvalContext, PlotSources};
use c6_core::EntityId;
use c6_core::{CityId, PlayerId, PlotId, Yields};
use c6_rules::{Channel, CompiledRules, TargetKind};
use c6_state::GameState;

pub(super) mod buildings;
mod districts;
pub(crate) use districts::adjacency_tourism;
pub use districts::district_output;
mod income;
pub use buildings::building_output;
pub use income::{IncomeQ8, research_turns};
use income::{rate, ticks};

pub const CITY_WORK_RADIUS: u32 = 3;

/// Plot output in hundredths. The observer supplies technology on neutral land.
pub fn plot_yields(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    observer: Option<PlayerId>,
) -> Yields {
    tile::<false>(rules, state, plot, observer, None)
}

/// XP2 compares the full plot with its natural output. Plot modifiers
/// supplied by buildings and policies count even when the tile is unworked.
pub(crate) fn developed_yields(
    r: &CompiledRules,
    s: &GameState,
    p: PlotId,
    actor: PlayerId,
) -> Yields {
    tile::<false>(r, s, p, Some(actor), None) - tile::<true>(r, s, p, Some(actor), None)
}

pub(super) fn prepared_plot(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    owner: PlayerId,
    sources: Option<&PlotSources>,
) -> Yields {
    tile::<false>(rules, state, plot, Some(owner), sources)
}

fn tile<const NATURAL: bool>(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    observer: Option<PlayerId>,
    sources: Option<&PlotSources>,
) -> Yields {
    // XP2 GetYield retains terrain and resource output under fallout.
    // Citizen assignment checks IsAllowedToWorkFallout, which permits a
    // valid owner. Pillaged improvements lose their own output below.
    let b = state.board();
    // Rules::Yields takes resource visibility and improvement upgrades
    // from the actual owner whenever the plot has one.
    let owner = b.owner(plot).or(observer);
    // Rules::Yields checks the wonder marker before terrain, resources
    // or specialists, including an unfinished site or damaged building.
    // Impassable terrain and features also return zero before adjacency.
    // This applies even to unowned plots scored for border expansion.
    if b.wonder(plot).is_some() || b.wonder_site(plot).is_some() || b.is_impassable(plot) {
        return Yields::ZERO;
    }
    if let Some(specialists) = super::citizens::specialists(rules, state, plot) {
        // District workers contribute only to the developed plot. XP2
        // returns zero before reading citizen yields in the natural pass.
        return if NATURAL {
            Yields::ZERO
        } else {
            specialists.yields
        };
    }
    let mut y = b.terrain(plot).base_yields();
    if b.is_hills(plot) {
        y.production += 100;
    }
    // Natural features replace terrain yields. Adjacent terrain doubling
    // applies once even when both tiles of one wonder are neighbors.
    let terrain_yields = y;
    let mut doubled = false;
    let mut adjacent = Yields::ZERO;
    if let Some(site) = b.landmark(plot) {
        y = site.yields;
        if let Some((era, bonus)) = site.era_yields
            && state.world_era() >= era
        {
            y += bonus;
        }
    } else {
        y += b.feature(plot).yields_on(b.terrain(plot));
    }
    let mut appeal = None;
    let unimproved = b.improvement(plot).is_none() && !b.has_camp(plot) && !b.has_goody(plot);
    let disasters = &state.climate().disasters;
    y += disasters.fertility(plot);
    // Great Bath counts all historical floods of the plot's river, including
    // events before construction and floods mitigated by a Dam.
    if !NATURAL
        // GetRiverInstanceForFloodplain uses the first registered
        // river at a confluence, independent of the current feature.
        && let Some(floodplain) = b.floodplain_rivers(plot).iter().min_by_key(|f| f.river)
        && let Some(river) = disasters.river(floodplain.river)
        && let Some(city) = b.city_owner(plot)
        && rules
            .wonders
            .iter()
            .any(|w| w.prevents_floods && state.operating_wonder_city(w.kind) == Some(city))
    {
        y.faith += 100 * river.floods.iter().sum::<u32>() as i32;
    }
    for n in b
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if let Some(w) = b
            .natural_wonder(n)
            .and_then(|k| rules.natural_wonders.get(k.index()))
        {
            if !doubled && w.site.double_terrain && b.natural_wonder(plot).is_none() {
                y += terrain_yields;
                doubled = true;
            }
            adjacent += w.adjacent;
        }
        if !NATURAL
            && let Some(k) = b.improvement(n)
            && let Some((food, production)) = rules.improvement(k).nazca_unlocks
            && !b.is_improvement_pillaged(n)
            && b.owner(n) == b.owner(plot)
            && let Some(p) = b.owner(plot).and_then(|id| state.players().get(id))
        {
            // Each intact line modifies adjacent plots of its owner, across city borders.
            adjacent.faith += 100;
            if b.resource(plot)
                .is_some_and(|k| state.sees_resource(p, rules.resource(k)))
            {
                adjacent.faith += 100;
            }
            if b.terrain(plot) == c6_rules::Terrain::Desert && p.has_civic(food) {
                adjacent.food += 100;
            }
            if !b.is_hills(plot) && p.has_tech(production) {
                adjacent.production += 100;
            }
        }
        // XP2 evaluates each adjacent district independently. The receiving
        // tile can belong to a different city of the same player. Only
        // pillaging the source building itself suppresses this bonus.
        if !NATURAL
            && unimproved
            && let Some(d) = b.district(n).and_then(|id| state.districts().get(id))
        {
            let rows = &rules.district(d.kind).adjacent_appeal_yields;
            if !rows.is_empty()
                && let Some(source) = state.cities().get(d.city)
                && Some(source.owner) == b.owner(plot)
            {
                for row in rows {
                    if source.has_operating_building(row.building)
                        && source.building_plot(row.building) == Some(n)
                    {
                        let value = *appeal.get_or_insert_with(|| {
                            crate::progression::parks::appeal(rules, state, plot)
                        });
                        if (row.minimum..=row.maximum).contains(&value) {
                            adjacent += row.yields;
                        }
                    }
                }
            }
        }
    }

    if let Some(res_kind) = b.resource(plot) {
        let res = rules.resource(res_kind);
        let revealed = (res.reveal_tech.is_none() && res.reveal_civic.is_none())
            || owner
                .and_then(|o| state.players().get(o))
                .is_some_and(|p| state.sees_resource(p, res));
        if revealed {
            y += res.yields;
        }
    }

    if !NATURAL
        && let Some(imp) = b.improvement(plot)
        && !b.is_improvement_pillaged(plot)
    {
        let def = rules.improvement(imp);
        y += improvement_yields(rules, state, plot, owner, def);
        if def.science_from_appeal_percent != 0 {
            let value = crate::progression::parks::appeal(rules, state, plot);
            y.science += 100 * (value * def.science_from_appeal_percent / 100);
        }
        if let Some((promotion, bonus)) = def.governor
            && let Some(city) = b.city_owner(plot)
            && b.owner(plot)
                .and_then(|id| state.players().get(id))
                .is_some_and(|p| p.has_established_promotion(city, promotion))
        {
            y += bonus;
        }
        if def.renewable_power > 0
            && let Some(city) = b.city_owner(plot)
            && owner.and_then(|o| state.players().get(o)).is_some_and(|p| {
                p.has_established_promotion(city, c6_rules::GovernorPromotion::RenewableEnergy)
            })
        {
            y.gold += 200;
        }
        if def.seaside_resort {
            y.gold += 100 * crate::progression::parks::appeal(rules, state, plot);
        }
    }
    // XP2 raises the developed terrain, feature and resource yields to the
    // center minimum before adjacent features, plot effects and drought.
    if !NATURAL && state.city_at_plot(plot).is_some() {
        y = center_minimum(y);
    }
    y += adjacent;
    if !NATURAL && crate::progression::parks::forestry(state, plot) {
        y.gold += 200;
    }
    // CityPlots creates the plot yield effect on acquisition. A prospective
    // owner cannot apply their plot modifiers to a border candidate.
    if !NATURAL && let Some(player) = b.owner(plot) {
        let mut ctx = EvalContext::for_player(player);
        ctx.plot = Some(plot);
        y += match sources {
            Some(rows) => rows.sum(rules, state, &ctx),
            None => modifiers::sum_yields(rules, state, TargetKind::Plot, Channel::YieldFlat, &ctx),
        };
    }
    if crate::disasters::drought_penalty(rules, state, plot) {
        y.food = (y.food - 100).max(0);
    }
    y
}

/// City center plot yields: terrain+feature raised to minimum 2 Food / 1 Production.
pub fn city_center_yields(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    owner: PlayerId,
) -> Yields {
    plot_yields(rules, state, plot, Some(owner))
}
fn center_minimum(mut y: Yields) -> Yields {
    if y.food < 200 {
        y.food = 200;
    }
    if y.production < 100 {
        y.production = 100;
    }
    y
}

/// Housing total for `city_id` (in whole housing, floored from hundredths).
pub fn city_housing(rules: &CompiledRules, state: &GameState, city_id: CityId) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let b = state.board();
    // Water housing: Fresh Water 5, Coast 3, None 2.
    let water = if b.has_fresh_water(city.plot)
        || state.has_city_state_bonus(city.owner, c6_rules::CityState::MohenjoDaro)
    {
        500
    } else if b.is_coastal_land(city.plot) {
        300
    } else {
        200
    };
    // XP2 Growth::HasAqueduct checks the six adjacent plots even when
    // the water housing bonus comes from a player effect.
    let aqueduct = b
        .geometry()
        .neighbors_raw(city.plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .filter_map(|p| state.districts().get(b.district(p)?))
        .any(|d| {
            d.completed
                && !d.pillaged
                && rules.district(d.kind).role == c6_rules::DistrictRole::Aqueduct
        });
    let water = if aqueduct {
        (water + 200).max(600)
    } else {
        water
    };
    let start = state
        .start_era()
        .opening()
        .settlement(city.first_city_at_founding);
    let mut hundredths = water + 100 * (i32::from(city.engineers.housing) + start.housing);

    for &plot in &city.territory {
        if let Some(kind) = b.operating_wonder(plot) {
            hundredths += rules.wonder(kind).housing * 100;
        }
    }
    // Operating buildings.
    for bi in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(bi) {
            hundredths += rules.buildings[bi].housing.max(0) * 100;
        }
    }
    // Operating districts.
    for &did in &city.districts {
        if let Some(d) = state.districts().get(did)
            && d.completed
            && !d.pillaged
        {
            let def = rules.district(d.kind);
            hundredths += def.housing * 100;
            if !def.appeal_housing.is_empty() {
                let appeal = crate::progression::parks::appeal(rules, state, d.plot);
                if let Some((_, bonus)) = def
                    .appeal_housing
                    .iter()
                    .find(|(minimum, _)| appeal >= *minimum)
                {
                    hundredths += bonus * 100;
                }
            }
        }
    }
    // Unpillaged improvements inside territory.
    for &p in &city.territory {
        if let Some(imp) = b.improvement(p)
            && !b.is_improvement_pillaged(p)
        {
            let def = rules.improvement(imp);
            if b.geometry().distance(city.plot, p) <= CITY_WORK_RADIUS {
                hundredths += def.housing_hundredths;
            }
            if def.housing_civic.is_some_and(|c| {
                state
                    .players()
                    .get(city.owner)
                    .is_some_and(|p| p.has_civic(c))
            }) {
                hundredths += 100;
            }
            if def.housing_tech.is_some_and(|tech| {
                state
                    .players()
                    .get(city.owner)
                    .is_some_and(|p| p.has_tech(tech))
            }) {
                hundredths += 100;
            }
        }
    }
    // Declarative modifiers (governments, policies, wonders).
    let ctx = EvalContext::for_city(city.owner, city_id);
    hundredths += modifiers::sum_i32(rules, state, TargetKind::City, Channel::Housing, &ctx) * 100;

    hundredths.max(0) / 100
}

/// Retainers and martial law both test HasGarrisonedUnit on defensible
/// districts. A pillaged Encampment no longer qualifies. The city center
/// can also count a based aircraft, and the defender test has no owner filter.
pub(crate) fn garrisons<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a c6_state::City,
    runtime: Option<&'a crate::SimRuntime>,
) -> impl Iterator<Item = &'a c6_state::Unit> {
    city.districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| {
            d.completed
                && (d.plot == city.plot
                    || (!d.pillaged && d.max_hp > 0 && rules.district(d.kind).defensible))
        })
        .filter_map(move |d| match runtime {
            Some(rt) => crate::combat::garrison(rules, state, rt, d.plot, true),
            None => state.units().iter().find_map(|(_, u)| {
                (u.plot == d.plot && crate::combat::can_garrison(rules, u, true)).then_some(u)
            }),
        })
}

/// XP2 Economic::GetAmenitiesNeeded, with two population per
/// amenity and no free population allowance.
pub fn amenities_needed(population: u16) -> i32 {
    i32::from(population.div_ceil(2))
}

/// Net amenities (`supply - ceil(pop/2)`).
pub fn city_net_amenities(rules: &CompiledRules, state: &GameState, city_id: CityId) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let demand = amenities_needed(city.population);
    let mut supply = state
        .start_era()
        .opening()
        .settlement(city.first_city_at_founding)
        .amenities
        + city.luxury_amenities as i32
        + i32::from(city.engineers.amenities);
    if let Some(activity) = city.district_activity(rules) {
        supply += i32::from(activity.amenities);
    }
    let b = state.board();
    for d in city
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
    {
        if d.completed
            && !d.pillaged
            && rules.district(d.kind).role == c6_rules::DistrictRole::Aqueduct
            && b.geometry()
                .neighbors_raw(d.plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|q| b.feature(q) == c6_rules::Feature::GeothermalFissure)
        {
            supply += 1;
        }
    }
    if city
        .territory
        .iter()
        .any(|&p| b.landmark(p).is_some_and(|s| s.thermal_pools))
    {
        // The second requirement is a plot test on the city subject.
        let entertainment = b
            .geometry()
            .neighbors_raw(city.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter_map(|p| state.districts().get(b.district(p)?))
            .any(|d| d.completed && !d.pillaged && rules.district(d.kind).entertainment_complex);
        supply += 1 + i32::from(entertainment);
    }
    let mut capped_amenities = 0;
    for &plot in &city.territory {
        if let Some(k) = b.improvement(plot)
            && !b.is_improvement_pillaged(plot)
        {
            let def = rules.improvement(k);
            supply += def.amenities;
            if def.water_amenity
                && (b.has_any_river(plot)
                    || b.geometry()
                        .neighbors_raw(plot)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                        .any(|q| {
                            b.terrain(q) == c6_rules::Terrain::Coast
                                || b.feature(q) == c6_rules::Feature::Lake
                        }))
            {
                supply += 1;
            }
            if let Some(civic) = def.amenity_limit_civic {
                let limit = 1 + i32::from(
                    state
                        .players()
                        .get(city.owner)
                        .is_some_and(|p| p.has_civic(civic)),
                );
                capped_amenities = (capped_amenities + 1).min(limit);
            }
        }
        if let Some(kind) = state.board().operating_wonder(plot) {
            supply += rules.wonder(kind).amenities;
        }
    }
    supply += capped_amenities;
    supply += i32::from(city.wonder_amenities);
    for bi in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(bi) {
            let def = &rules.buildings[bi];
            if def.regional.is_none() {
                supply += def.amenities;
                if def.powered_amenities != 0 && super::power::fully_powered(rules, state, city) {
                    supply += def.powered_amenities;
                }
            }
        }
    }
    let ctx = EvalContext::for_city(city.owner, city_id);
    supply += modifiers::sum_i32(rules, state, TargetKind::City, Channel::Amenities, &ctx);
    supply += super::regional::amenities(rules, state, city);
    supply - demand - i32::from(city.weariness_amenities)
}

/// Happiness grants change non-food rates only. The growth modifier
/// still uses the original tier value.
fn happiness_yield(city: &c6_state::City, net: i32) -> i32 {
    let percent = amenity_modifiers(net).1;
    if city.engineers.happiness_yields && percent > 0 {
        percent + percent / 5
    } else {
        percent
    }
}

/// (growth_percent, non_food_yield_percent) from net amenities (verified GS table).
#[inline]
pub fn amenity_modifiers(net: i32) -> (i32, i32) {
    if net >= 5 {
        (20, 20)
    } else if net >= 3 {
        (10, 10)
    } else if net >= 0 {
        (0, 0)
    } else if net >= -2 {
        (-15, -10)
    } else if net >= -4 {
        (-30, -20)
    } else if net >= -6 {
        (-100, -30)
    } else {
        (-100, -40)
    }
}

/// Housing growth multiplier in percent (`100`, `50`, `25`, `0`).
#[inline]
pub fn housing_growth_percent(housing: i32, pop: u16) -> i32 {
    let surplus = housing.max(0) - pop as i32;
    if surplus >= 2 {
        100
    } else if surplus == 1 {
        50
    } else if surplus >= -4 {
        25
    } else {
        0
    }
}

/// Complete recurring yields for `city_id` (in hundredths).
pub fn city_yields(rules: &CompiledRules, state: &GameState, city_id: CityId) -> Yields {
    opening_yields(&mut modifiers::YieldBatch::new(rules, state), city_id).yields
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OpeningYields {
    pub yields: Yields,
    pub amenities: i32,
    pub food_q8: i64,
    pub production_q8: i64,
    pub income: IncomeQ8,
    pub overflow_cap_q8: i64,
}

/// Whole output, truncating after Q8 modifiers and before conversion
/// to the hundredths used by the ordinary display.
pub fn city_output_whole(rules: &CompiledRules, state: &GameState, city: CityId) -> [i32; 6] {
    let y = opening_yields(&mut modifiers::YieldBatch::new(rules, state), city);
    [
        y.food_q8,
        y.production_q8,
        y.income.gold,
        y.income.science,
        y.income.culture,
        y.income.faith,
    ]
    .map(|x| (x >> 8) as i32)
}

impl OpeningYields {
    pub(crate) fn surplus_q8(&self, population: u16) -> i64 {
        self.food_q8 - i64::from(population) * 2 * 256
    }
}

pub(crate) fn opening_yields(
    batch: &mut modifiers::YieldBatch<'_>,
    city_id: CityId,
) -> OpeningYields {
    opening_for_item(batch, city_id, None)
}

/// Preview production in hundredths. Projects read the active order's
/// yield. Other previews select the requested production kind.
pub fn production_yield(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    item: c6_state::ProductionItem,
) -> i32 {
    forecast_output(rules, state, city, item).yields.production
}

pub(super) fn forecast_output(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    item: c6_state::ProductionItem,
) -> OpeningYields {
    // GetTurnsLeft(project) uses the unqualified GetYield, including
    // the active order's production kind. Other previews supply a kind.
    let candidate = (!matches!(item, c6_state::ProductionItem::Project(_))).then_some(item);
    opening_for_item(
        &mut modifiers::YieldBatch::new(rules, state),
        city,
        candidate,
    )
}

fn unit_production_percent(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    order: Option<c6_state::ProductionItem>,
) -> i32 {
    // AddProductionSpecificYield rounds the city-wide unit factor back
    // to percentage points. DoBuilds omits these for the overflow cap.
    if order.and_then(c6_state::ProductionItem::unit).is_some() {
        let bonus =
            modifiers::production_bonus_q8(rules, state, Channel::CityUnitProductionPercent, ctx);
        (bonus * 100 + 128) >> 8
    } else {
        0
    }
}

fn opening_for_item(
    batch: &mut modifiers::YieldBatch<'_>,
    city_id: CityId,
    item: Option<c6_state::ProductionItem>,
) -> OpeningYields {
    let (rules, state) = batch.snapshot();
    let Some(city) = state.cities().get(city_id) else {
        return OpeningYields::default();
    };
    let sources = PlotSources::new(rules, state, city.owner, Some(city_id));
    opening_for_workers(batch, city, &city.worked_plots, item, sources.as_ref())
}

pub(super) fn opening_for_workers(
    batch: &mut modifiers::YieldBatch<'_>,
    city: &c6_state::City,
    workers: &[PlotId],
    item: Option<c6_state::ProductionItem>,
    sources: Option<&PlotSources>,
) -> OpeningYields {
    let city_id = city.id;
    let (rules, state) = batch.snapshot();
    let output = |p| prepared_plot(rules, state, p, city.owner, sources);
    let mut y = output(city.plot);

    for &plot in &city.territory {
        if let Some(kind) = state.board().operating_wonder(plot) {
            y += rules.wonder(kind).yields;
        }
    }
    // Worked plots.
    for &p in workers {
        if p != city.plot {
            y += output(p);
        }
    }

    // Operating buildings.
    for bi in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(bi) {
            if rules.buildings[bi].regional.is_none() {
                y += buildings::intrinsic(rules, state, city, &rules.buildings[bi]);
            }
        }
    }

    let mut plant_copy = 0;
    let mut specialties = 0;
    // The population policy adjusts buildings independently of district
    // damage. A pillaged district supplies no adjacency for the second tier.
    for &did in &city.districts {
        if let Some(d) = state.districts().get(did)
            && d.completed
        {
            let mut ctx = EvalContext::for_city(city.owner, city_id);
            ctx.plot = Some(d.plot);
            let (raw, adj) = if d.pillaged {
                (Yields::ZERO, Yields::ZERO)
            } else {
                districts::output(batch, d, ctx)
            };
            let role = rules.district(d.kind).role;
            use c6_rules::DistrictRole::*;
            let boost = buildings::policy_percent(rules, state, ctx, role, raw);
            if boost != 0 {
                for bi in city
                    .buildings
                    .iter_ones()
                    .filter(|&i| !city.pillaged_buildings.contains(i))
                {
                    let b = &rules.buildings[bi];
                    if rules.district(b.district).role == role {
                        y += buildings::policy_bonus(rules, state, &ctx, b, boost);
                    }
                }
            }
            if d.pillaged {
                continue;
            }
            specialties += i32::from(rules.district(d.kind).specialty);
            // Buildings::GetYieldChange copies the full operating district
            // yield (base plus modified adjacency), before city modifiers.
            if matches!(role, Campus | IndustrialZone | Harbor) {
                use c6_rules::DistrictCopy::*;
                for i in city.buildings.iter_ones() {
                    let b = &rules.buildings[i];
                    if let Some(copy) = &b.district_copy
                        && rules.district(b.district).role == role
                        && !city.pillaged_buildings.contains(i)
                    {
                        match copy {
                            ScienceToFaith => y.faith += adj.science,
                            GoldToProduction => y.production += adj.gold,
                            ProductionToProduction => plant_copy = adj.production,
                        }
                    }
                }
            }
            y += adj;
        }
    }

    y += super::regional::yields(rules, state, city, plant_copy);
    // The free center is implicit. Workers include repeated specialist jobs.
    let idle = usize::from(city.population).saturating_sub(workers.len());
    y.gold += idle as i32 * 50;
    let routes = trade::city_income(rules, state, city_id);

    // Unified declarative flat city yield modifiers (e.g. Urban Planning +1P, God King, Autocracy).
    let ctx = EvalContext::for_city(city.owner, city_id);
    y += batch.sum(TargetKind::City, Channel::YieldFlat, &ctx);
    if specialties > 0 {
        y.faith += 100
            * specialties
            * modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::FaithPerDistrict,
                &ctx,
            );
    }

    let order = item.or_else(|| city.active_order().map(|o| o.item));
    let (envoys, kilwa) = batch.envoy_yields(city, order);
    let production = y.production;
    y += envoys;
    let extra = modifiers::sum_yields(
        rules,
        state,
        TargetKind::City,
        Channel::LocalYieldPercent,
        &ctx,
    );
    // XP2 combines local, production-kind, happiness and loyalty modifiers
    // in one attribute, then clamps the combined percentage once.
    let amenities = city_net_amenities(rules, state, city_id);
    let amenity_pct = happiness_yield(city, amenities);
    let non_food_pct = amenity_pct
        + modifiers::sum_i32(rules, state, TargetKind::City, Channel::YieldPercent, &ctx);
    let overflow_cap_q8 = rate(
        ticks(production) + i64::from(routes.production),
        extra.production + non_food_pct,
    );
    let unit_pct = unit_production_percent(rules, state, &ctx, order);
    let extra = extra + kilwa;
    let production_q8 = rate(
        ticks(y.production) + i64::from(routes.production),
        extra.production + non_food_pct + unit_pct,
    );
    // XP2 divides once for the whole population. Project credits and
    // transport efficiency already carry ticks. Sum before applying rates.
    use c6_rules::ProjectYield::*;
    let project = |k: c6_rules::ProjectYield| i64::from(city.project_yields_q8[k as usize]);
    let mut income = IncomeQ8::flat(y);
    income.gold += project(Gold) + i64::from(routes.gold);
    income.science +=
        project(Science) + i64::from(routes.science) + ticks(i32::from(city.population) * 50);
    income.culture +=
        project(Culture) + i64::from(routes.culture) + ticks(i32::from(city.population) * 30);
    income.faith += project(Faith) + i64::from(routes.faith);
    income.modify(extra, non_food_pct);
    y = income.hundredths(y);
    let food_q8 = rate(ticks(y.food) + i64::from(routes.food), extra.food);
    y.food = (food_q8 * 100 / 256) as i32;
    // Display the same modified ticks as the construction queue. Applying
    // the rate again in hundredths can round a fractional route up.
    y.production = (production_q8 * 100 / 256) as i32;

    OpeningYields {
        yields: y,
        amenities,
        food_q8,
        production_q8,
        income,
        overflow_cap_q8,
    }
}

/// XP2 evaluates improvement adjacencies for the current owner of the
/// improved tile. The neighboring improvements may belong to other players.
/// The same improvement contribution drives worked plots and Flight tourism.
fn improvement_yields(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    owner: Option<PlayerId>,
    def: &c6_rules::ImprovementDef,
) -> Yields {
    let mut y = def.yields;
    y += improvement_adjacency(rules, state, plot, def);
    if let Some(player) = owner.and_then(|id| state.players().get(id)) {
        use c6_rules::resources::YieldRequirement::*;
        for &(requirement, bonus) in &def.bonus_yields {
            if match requirement {
                Tech(t) => player.has_tech(t),
                Civic(c) => player.has_civic(c),
            } {
                y += bonus;
            }
        }
    }
    if def.production_civic.is_some_and(|civic| {
        owner
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.has_civic(civic))
    }) {
        y.production += 100;
    }
    if !def.district_yields.is_empty() {
        let board = state.board();
        for adjacent in board
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            // A named adjacency row tests the precise district type across
            // any border. Pillaged and incomplete districts do not count.
            if let Some(d) = board
                .district(adjacent)
                .and_then(|id| state.districts().get(id))
                && d.completed
                && !d.pillaged
                && let Some((_, amount)) =
                    def.district_yields.iter().find(|(kind, _)| d.kind == *kind)
            {
                y += *amount;
            }
        }
    }
    y
}

pub fn improvement_adjacency(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    def: &c6_rules::ImprovementDef,
) -> Yields {
    improvement_adjacency_with_site(rules, state, plot, def, None)
}

/// Evaluate an added district without placing it. Each adjacency row is
/// divided separately before and after the change.
pub fn improvement_adjacency_with_site(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    def: &c6_rules::ImprovementDef,
    added: Option<(PlotId, c6_core::DistrictKind)>,
) -> Yields {
    if def.adjacency.is_empty() {
        return Yields::ZERO;
    }
    let b = state.board();
    let Some(owner) = b.owner(plot).and_then(|p| state.players().get(p)) else {
        return Yields::ZERO;
    };
    let mut y = Yields::ZERO;
    use c6_rules::ImprovementNeighbor::*;
    use c6_rules::resources::YieldRequirement;
    let known = |progress| match progress {
        YieldRequirement::Tech(t) => owner.has_tech(t),
        YieldRequirement::Civic(c) => owner.has_civic(c),
    };
    let neighbors = || {
        b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
    };
    for row in &def.adjacency {
        if row
            .required_progress
            .is_some_and(|progress| !known(progress))
            || row.obsolete.is_some_and(known)
        {
            continue;
        }
        // Feature and district rows are rounded independently. The Moai's
        // two plot modifiers are predicates, each payable once.
        let n = match row.neighbor {
            OnFeature(f) => usize::from(b.feature(plot) == f),
            AdjacentWonder => usize::from(neighbors().any(|p| b.operating_wonder(p).is_some())),
            Coastal => usize::from(neighbors().any(|p| b.terrain(p) == c6_rules::Terrain::Coast)),
            // PlotAdjacentResourceClassTypeMatches tests the actual deposit
            // once. Ordinary adjacency rows below count revealed deposits.
            AnyAdjacentResource(class) => usize::from(neighbors().any(|p| {
                b.resource(p)
                    .is_some_and(|k| rules.resource(k).class == class)
            })),
            VolcanicSoilNearby => usize::from(
                neighbors()
                    .chain(std::iter::once(plot))
                    .any(|p| b.feature(p) == c6_rules::Feature::VolcanicSoil),
            ),
            source => neighbors()
                .filter(|&p| match source {
                    Improvement(k) => b.improvement(p) == Some(k) && !b.is_improvement_pillaged(p),
                    Feature(f) => b.feature(p) == f,
                    SeaResource => {
                        b.terrain(p).is_water()
                            && owner.discovered.contains(p.index())
                            && b.resource(p).is_some_and(|k| {
                                let res = rules.resource(k);
                                res.class != c6_rules::ResourceClass::Artifact
                                    && state.sees_resource(owner, res)
                            })
                    }
                    Resource(class) => b.resource(p).is_some_and(|k| {
                        let res = rules.resource(k);
                        res.class == class
                            && owner.discovered.contains(p.index())
                            && state.sees_resource(owner, res)
                    }),
                    OwnedDistrict if added.is_some_and(|(site, _)| site == p) => true,
                    District(k) if added == Some((p, k)) => true,
                    OwnedDistrict | District(_) => b
                        .district(p)
                        .and_then(|id| state.districts().get(id))
                        .is_some_and(|d| {
                            d.completed
                                && !d.pillaged
                                && match source {
                                    District(k) => d.kind == k,
                                    _ => b.owner(p) == Some(owner.id),
                                }
                        }),
                    OnFeature(_)
                    | AdjacentWonder
                    | Coastal
                    | VolcanicSoilNearby
                    | AnyAdjacentResource(_) => unreachable!(),
                })
                .count(),
        };
        for _ in 0..n / usize::from(row.required) {
            y += row.yields;
        }
    }
    y
}
