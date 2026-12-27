//! Recurring yields, housing, amenities, district adjacency and citizen assignment.

use super::trade;
use crate::modifiers::{self, EvalContext, PlotSources};
use c6_core::EntityId;
use c6_core::{CityId, PlayerId, PlotId, Yields};
use c6_rules::{Channel, CompiledRules, TargetKind};
use c6_state::GameState;

pub const CITY_WORK_RADIUS: u32 = 3;

/// Base yields of a single plot (in hundredths).
pub fn plot_yields(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    owner: Option<PlayerId>,
) -> Yields {
    tile::<false>(rules, state, plot, owner, None)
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
    owner: Option<PlayerId>,
    sources: Option<&PlotSources>,
) -> Yields {
    if state.fallout(plot) > 0 {
        return Yields::ZERO;
    }
    let b = state.board();
    if let Some(specialists) = super::citizens::specialists(rules, state, plot) {
        return specialists.yields;
    }
    let mut y = b.terrain(plot).base_yields();
    if b.is_hills(plot) {
        y.production += 100;
    }
    // Natural features replace terrain yields. Adjacent terrain doubling
    // applies once even when both tiles of one wonder are neighbors.
    let terrain_yields = y;
    let mut doubled = false;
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
        && b.feature(plot) == c6_rules::Feature::Floodplains
        && let Some(floodplain) = b.floodplain(plot)
        && let Some(river) = disasters.river(floodplain.river)
        && let Some(city) = b.city_owner(plot)
        && rules
            .wonders
            .iter()
            .any(|w| w.prevents_floods && state.wonder_city(w.kind) == Some(city))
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
            y += w.adjacent;
        }
        if !NATURAL
            && let Some(k) = b.improvement(n)
            && let Some((food, production)) = rules.improvement(k).nazca_unlocks
            && !b.is_improvement_pillaged(n)
            && b.owner(n) == b.owner(plot)
            && let Some(p) = b.owner(plot).and_then(|id| state.players().get(id))
        {
            // Each intact line modifies adjacent plots of its owner, across city borders.
            y.faith += 100;
            if b.resource(plot)
                .is_some_and(|k| state.sees_resource(p, rules.resource(k)))
            {
                y.faith += 100;
            }
            if b.terrain(plot) == c6_rules::Terrain::Desert && p.has_civic(food) {
                y.food += 100;
            }
            if !b.is_hills(plot) && p.has_tech(production) {
                y.production += 100;
            }
        }
        // XP2 evaluates each adjacent district independently. The receiving
        // tile can belong to a different city of the same player. Only
        // pillaging the source building itself suppresses this bonus.
        if unimproved && let Some(d) = b.district(n).and_then(|id| state.districts().get(id)) {
            let rows = &rules.district(d.kind).adjacent_appeal_yields;
            if !rows.is_empty()
                && let Some(source) = state.cities().get(d.city)
                && Some(source.owner) == b.owner(plot)
            {
                for row in rows {
                    if source.has_operating_building(row.building) {
                        let value = *appeal.get_or_insert_with(|| {
                            crate::progression::parks::appeal(rules, state, plot)
                        });
                        if (row.minimum..=row.maximum).contains(&value) {
                            y += row.yields;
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
    if !NATURAL && crate::progression::parks::forestry(state, plot) {
        y.gold += 200;
    }
    if !NATURAL && let Some(player) = owner {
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
    center_minimum(plot_yields(rules, state, plot, Some(owner)))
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
        if let Some(kind) = b.wonder(plot) {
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

pub(crate) fn garrisoned(rules: &CompiledRules, state: &GameState, city: &c6_state::City) -> bool {
    state.players().get(city.owner).is_some_and(|owner| {
        owner.units.iter().any(|&id| {
            state.units().get(id).is_some_and(|u| {
                let def = rules.unit(u.kind);
                def.domain != c6_rules::Domain::Air
                    && def.is_combat()
                    && state
                        .board()
                        .district(u.plot)
                        .and_then(|did| state.districts().get(did))
                        .is_some_and(|d| {
                            d.city == city.id && d.completed && rules.district(d.kind).defensible
                        })
            })
        })
    })
}

/// Net amenities (`supply - ceil(pop/2)`).
pub fn city_net_amenities(rules: &CompiledRules, state: &GameState, city_id: CityId) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let demand = (city.population as i32 + 1) / 2;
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
        if let Some(kind) = state.board().wonder(plot) {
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
                if def.powered_amenities != 0 && city.fully_powered(rules) {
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
    pub production_q8: i64,
    pub overflow_cap_q8: i64,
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
    let mut y = center_minimum(output(city.plot));

    for &plot in &city.territory {
        if let Some(kind) = state.board().wonder(plot) {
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
                let def = &rules.buildings[bi];
                y += def.yields;
                if def.faith_per_era > 0 {
                    let built = city
                        .building_eras
                        .iter()
                        .find(|(b, _)| *b == def.kind)
                        .map_or(0, |(_, era)| *era as i32);
                    y.faith += 100 * def.faith_per_era * (state.world_era() as i32 - built).max(0);
                }
            }
        }
    }

    let mut plant_copy = 0;
    let mut specialties = 0;
    // Completed unpillaged districts adjacency.
    for &did in &city.districts {
        if let Some(d) = state.districts().get(did)
            && d.completed
            && !d.pillaged
        {
            let mut ctx = EvalContext::for_city(city.owner, city_id);
            ctx.plot = Some(d.plot);
            let pct = modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::DistrictAdjacencyPercent,
                &ctx,
            );
            let mut adj =
                super::district_adjacency_yields(rules, state, d.kind, d.plot).scale_percent(pct);
            specialties += i32::from(rules.district(d.kind).specialty);
            let role = rules.district(d.kind).role;
            use c6_rules::DistrictRole::*;
            ctx.adjacency = match role {
                Campus => adj.science,
                CommercialHub => adj.gold,
                TheaterSquare => adj.culture,
                HolySite => adj.faith,
                _ => 0,
            } / 100;
            if matches!(role, Campus | CommercialHub | TheaterSquare | HolySite) {
                let boost = modifiers::sum_i32(
                    rules,
                    state,
                    TargetKind::City,
                    Channel::BuildingYieldPercent,
                    &ctx,
                );
                if boost != 0 {
                    for bi in city
                        .buildings
                        .iter_ones()
                        .filter(|&i| !city.pillaged_buildings.contains(i))
                    {
                        let b = &rules.buildings[bi];
                        if rules.district(b.district).role != role {
                            continue;
                        }
                        let mut base = b.yields;
                        if city.fully_powered(rules) {
                            for m in &b.modifiers {
                                if m.predicate == c6_rules::Predicate::CityPowered
                                    && let c6_rules::ModifierOp::AddYields(v) = m.op
                                {
                                    base += v;
                                }
                            }
                        }
                        match role {
                            Campus => y.science += base.science * boost / 100,
                            CommercialHub => y.gold += base.gold * boost / 100,
                            TheaterSquare => y.culture += base.culture * boost / 100,
                            HolySite => y.faith += base.faith * boost / 100,
                            _ => {}
                        }
                    }
                }
            }
            if role == HolySite && adj.faith > 0 {
                adj.food += adj.faith
                    * modifiers::sum_i32(
                        rules,
                        state,
                        TargetKind::City,
                        Channel::FaithAdjacencyFoodPercent,
                        &ctx,
                    )
                    / 100;
            }
            if role == HolySite && state.great_people().holy_science == Some(did) {
                adj.science += adj.faith;
            }
            // Mirrored adjacency includes modifiers to the source yield.
            if matches!(role, CommercialHub | Harbor) && adj.gold > 0 {
                adj.science += adj.gold / 100
                    * modifiers::sum_i32(
                        rules,
                        state,
                        TargetKind::City,
                        Channel::GoldAdjacencySciencePercent,
                        &ctx,
                    );
            }
            if role == Campus && adj.science > 0 {
                adj.production += adj.science / 100
                    * modifiers::sum_i32(
                        rules,
                        state,
                        TargetKind::City,
                        Channel::ScienceAdjacencyProductionPercent,
                        &ctx,
                    );
            }
            // Direct district yield changes are separate from mirrored and scaled adjacency.
            adj += batch.sum(TargetKind::City, Channel::DistrictYieldFlat, &ctx);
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
            if adj.production != 0 {
                adj.production += adj.production
                    * modifiers::sum_i32(
                        rules,
                        state,
                        TargetKind::City,
                        Channel::DistrictProductionYieldPercent,
                        &ctx,
                    )
                    / 100;
            }
            y += adj;
            if rules.district(d.kind).role == c6_rules::DistrictRole::HolySite {
                y.production += adj.faith
                    * modifiers::sum_i32(
                        rules,
                        state,
                        TargetKind::City,
                        Channel::HolySiteProductionPercent,
                        &ctx,
                    )
                    / 100;
            }
        }
    }

    y += super::regional::yields(rules, state, city, plant_copy);
    // Stock project amounts are Q8. Sum individual credits before
    // converting to the public hundredth-unit city yield.
    if city.project_yields_q8 != [0; 4] {
        use c6_rules::ProjectYield::*;
        let income = |k: c6_rules::ProjectYield| {
            (i64::from(city.project_yields_q8[k as usize]) * 100 / 256) as i32
        };
        y.gold += income(Gold);
        y.faith += income(Faith);
        y.science += income(Science);
        y.culture += income(Culture);
    }

    // Passive per-citizen yields: +0.5 Science, +0.3 Culture.
    y.science += (city.population as i32) * 50;
    y.culture += (city.population as i32) * 30;

    // Active outgoing trade route yields.
    y += trade::city_trade_route_yields(rules, state, city_id);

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

    let (envoys, kilwa) =
        batch.envoy_yields(city, item.or_else(|| city.active_order().map(|o| o.item)));
    let production = y.production;
    y += envoys;
    let extra = modifiers::sum_yields(
        rules,
        state,
        TargetKind::City,
        Channel::LocalYieldPercent,
        &ctx,
    );
    let apply = |v: i32, pct: i32| (i64::from(v) * i64::from(100 + pct.max(-100)) / 100) as i32;
    // XP2 combines local, production-kind, happiness and loyalty modifiers
    // in one attribute, then clamps the combined percentage once.
    let amenities = city_net_amenities(rules, state, city_id);
    let (_, amenity_pct) = amenity_modifiers(amenities);
    let non_food_pct = amenity_pct
        + modifiers::sum_i32(rules, state, TargetKind::City, Channel::YieldPercent, &ctx);
    // GameAttribute::Value adds the signed percentage change to the
    // original Q8 amount. Truncating the combined result instead loses
    // a tick under penalties, and public hundredths lose further precision.
    let production_rate = |base: i32, pct: i32| {
        let ticks = i64::from(base) * 256 / 100;
        ticks + ticks * i64::from(pct.max(-100)) / 100
    };
    let overflow_cap_q8 = production_rate(production, extra.production + non_food_pct);
    let extra = extra + kilwa;
    let production_q8 = production_rate(y.production, extra.production + non_food_pct);
    if non_food_pct != 0 || extra != Yields::ZERO {
        y.food = apply(y.food, extra.food);
        y.production = apply(y.production, extra.production + non_food_pct);
        y.gold = apply(y.gold, extra.gold + non_food_pct);
        y.science = apply(y.science, extra.science + non_food_pct);
        y.culture = apply(y.culture, extra.culture + non_food_pct);
        y.faith = apply(y.faith, extra.faith + non_food_pct);
    }

    OpeningYields {
        yields: y,
        amenities,
        production_q8,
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
            Coastal => usize::from(neighbors().any(|p| b.terrain(p) == c6_rules::Terrain::Coast)),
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
                    Coastal | VolcanicSoilNearby => unreachable!(),
                })
                .count(),
        };
        for _ in 0..n / usize::from(row.required) {
            y += row.yields;
        }
    }
    y
}
