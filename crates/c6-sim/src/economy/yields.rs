//! Recurring yields, housing, amenities, district adjacency and citizen assignment.

use super::trade;
use crate::modifiers::{self, EvalContext};
use c6_core::EntityId;
use c6_core::{CityId, DistrictKind, PlayerId, PlotId, Yields};
use c6_rules::{Channel, CompiledRules, TargetKind, Terrain};
use c6_state::{CitizenFocus, GameState, WorldMut};

pub const CITY_WORK_RADIUS: u32 = 3;

/// Base yields of a single plot (in hundredths).
pub fn plot_yields(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    owner: Option<PlayerId>,
) -> Yields {
    if state.fallout(plot) > 0 {
        return Yields::ZERO;
    }
    let b = state.board();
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
    let disasters = &state.climate().disasters;
    y += disasters.fertility(plot);
    // Great Bath counts all historical floods of the plot's river, including
    // events before construction and floods mitigated by a Dam.
    if b.feature(plot) == c6_rules::Feature::Floodplains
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
    }

    if let Some(res_kind) = b.resource(plot) {
        let res = rules.resource(res_kind);
        let revealed = (res.reveal_tech.is_none() && res.reveal_civic.is_none())
            || owner
                .and_then(|o| state.players().get(o))
                .is_some_and(|p| p.sees_resource(res));
        if revealed {
            y += res.yields;
        }
    }

    if let Some(imp) = b.improvement(plot)
        && !b.is_improvement_pillaged(plot)
    {
        let def = rules.improvement(imp);
        y += def.yields;
        y.food += improvement_food(state, plot, def) * 100;
        if def.production_civic.is_some_and(|civic| {
            owner
                .and_then(|o| state.players().get(o))
                .is_some_and(|p| p.has_civic(civic))
        }) {
            y.production += 100;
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
            y.gold += 100 * crate::progression::parks::appeal(rules, state, plot).max(0);
        }
    }
    if let Some(player) = owner {
        let mut ctx = EvalContext::for_player(player);
        ctx.plot = Some(plot);
        y += modifiers::sum_yields(rules, state, TargetKind::Plot, Channel::YieldFlat, &ctx);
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
    let mut y = plot_yields(rules, state, plot, Some(owner));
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
    let water = if b.has_fresh_water(city.plot) {
        500
    } else if b.is_coastal_land(city.plot) {
        300
    } else {
        200
    };
    let mut hundredths = water + 100 * i32::from(city.engineers.housing);

    for &plot in &city.territory {
        if let Some(kind) = b.wonder(plot) {
            hundredths += rules.wonder(kind).housing * 100;
        }
    }
    // Operating buildings.
    for bi in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(bi) {
            hundredths += rules.buildings[bi].housing * 100;
        }
    }
    // Operating districts.
    for &did in &city.districts {
        if let Some(d) = state.districts().get(did)
            && d.completed
            && !d.pillaged
        {
            hundredths += rules.district(d.kind).housing * 100;
        }
    }
    // Unpillaged improvements inside territory.
    for &p in &city.territory {
        if let Some(imp) = b.improvement(p)
            && !b.is_improvement_pillaged(p)
        {
            let def = rules.improvement(imp);
            hundredths += def.housing_hundredths;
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

    hundredths / 100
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
    let mut supply = city.luxury_amenities as i32 + i32::from(city.engineers.amenities);
    if let Some(activity) = city.district_activity(rules) {
        supply += i32::from(activity.amenities);
    }
    let b = state.board();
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
    for &plot in &city.territory {
        if let Some(kind) = state.board().wonder(plot) {
            supply += rules.wonder(kind).amenities;
        }
    }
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

/// District adjacency yields for a single completed district.
pub fn district_adjacency_yields(
    rules: &CompiledRules,
    state: &GameState,
    district_kind: DistrictKind,
    plot: PlotId,
) -> Yields {
    let b = state.board();
    let geom = b.geometry();
    use c6_rules::DistrictRole;
    let mut y = Yields::ZERO;
    let mut mountains = 0;
    let mut rainforest = 0;
    let mut woods = 0;
    let mut districts_adj = 0;
    let mut coast_res = 0;
    let mut mines = 0;

    for n in geom.neighbors_raw(plot) {
        let Some(n) = n.into_option() else { continue };
        if let Some(site) = b.landmark(n) {
            let d = rules.district(district_kind);
            if d.role == DistrictRole::HolySite {
                y.faith += 200;
            }
            if site.thermal_pools {
                let base = d.replaces.map_or(d, |kind| rules.district(kind));
                match base.role {
                    DistrictRole::TheaterSquare => y.culture += 200,
                    DistrictRole::CommercialHub => y.gold += 200,
                    DistrictRole::HolySite => y.faith += 100,
                    DistrictRole::Campus if !d.unique => y.science += 200,
                    _ => {}
                }
            }
        }
        if b.terrain(n) == Terrain::Mountain {
            mountains += 1;
        }
        match b.feature(n) {
            c6_rules::Feature::Rainforest => rainforest += 1,
            c6_rules::Feature::Woods => woods += 1,
            _ => {}
        }
        if b.district(n).is_some() {
            districts_adj += 1;
        }
        if b.terrain(n) == Terrain::Coast && b.resource(n).is_some() {
            coast_res += 1;
        }
        if let Some(imp) = b.improvement(n)
            && !b.is_improvement_pillaged(n)
            && rules.improvement(imp).mine
        {
            mines += 1;
        }
    }

    match rules.district(district_kind).role {
        DistrictRole::Campus => {
            y.science += (mountains + rainforest / 2 + districts_adj / 2) * 100;
        }
        DistrictRole::HolySite => {
            y.faith += (mountains + woods / 2 + districts_adj / 2) * 100;
            if let Some(owner) = b.owner(plot) {
                let mut ctx = EvalContext::for_player(owner);
                for adj in geom
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                {
                    ctx.plot = Some(adj);
                    y.faith += modifiers::sum_i32(
                        rules,
                        state,
                        TargetKind::Plot,
                        Channel::HolySiteAdjacency,
                        &ctx,
                    ) * 100;
                }
            }
        }
        DistrictRole::CommercialHub => {
            let river = if b.has_any_river(plot) { 2 } else { 0 };
            y.gold += (river + districts_adj / 2) * 100;
        }
        DistrictRole::Harbor => {
            let city_adj = geom
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|n| state.city_at_plot(n).is_some());
            y.gold += (if city_adj { 2 } else { 0 } + coast_res + districts_adj / 2) * 100;
        }
        DistrictRole::IndustrialZone => {
            y.production += (mines + districts_adj / 2) * 100;
        }
        DistrictRole::TheaterSquare => {
            let wonders_adj = geom
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .filter(|&n| b.wonder(n).is_some())
                .count() as i32;
            y.culture += (wonders_adj * 2 + districts_adj / 2) * 100;
        }
        _ => {}
    }
    y
}

/// Complete recurring yields for `city_id` (in hundredths).
pub fn city_yields(rules: &CompiledRules, state: &GameState, city_id: CityId) -> Yields {
    opening_yields(&mut modifiers::YieldBatch::new(rules, state), city_id).yields
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OpeningYields {
    pub yields: Yields,
    pub amenities: i32,
}

pub(crate) fn opening_yields(
    batch: &mut modifiers::YieldBatch<'_>,
    city_id: CityId,
) -> OpeningYields {
    let (rules, state) = batch.snapshot();
    let Some(city) = state.cities().get(city_id) else {
        return OpeningYields::default();
    };
    let mut y = city_center_yields(rules, state, city.plot, city.owner);

    for &plot in &city.territory {
        if let Some(kind) = state.board().wonder(plot) {
            y += rules.wonder(kind).yields;
        }
    }
    // Worked plots.
    for &p in &city.worked_plots {
        if p != city.plot {
            y += plot_yields(rules, state, p, Some(city.owner));
        }
    }

    // Operating buildings.
    for bi in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(bi) {
            if rules.buildings[bi].regional.is_none() {
                y += rules.buildings[bi].yields;
            }
        }
    }

    y += super::regional::yields(rules, state, city);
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
            let extra = modifiers::sum_yields(
                rules,
                state,
                TargetKind::City,
                Channel::DistrictAdjacencyFlat,
                &ctx,
            );
            let mut adj = (district_adjacency_yields(rules, state, d.kind, d.plot) + extra)
                .scale_percent(pct);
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
            if role == Neighborhood {
                adj += batch.sum(TargetKind::City, Channel::DistrictYieldFlat, &ctx);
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

    let extra = modifiers::sum_yields(
        rules,
        state,
        TargetKind::City,
        Channel::LocalYieldPercent,
        &ctx,
    );
    if extra != Yields::ZERO {
        let apply = |v: i32, pct: i32| (i64::from(v) * i64::from(100 + pct.max(-100)) / 100) as i32;
        y.food = apply(y.food, extra.food);
        y.production = apply(y.production, extra.production);
        y.gold = apply(y.gold, extra.gold);
        y.science = apply(y.science, extra.science);
        y.culture = apply(y.culture, extra.culture);
        y.faith = apply(y.faith, extra.faith);
    }

    // Happiness and loyalty are additive percentage points on non-food yields.
    let amenities = city_net_amenities(rules, state, city_id);
    let (_, amenity_pct) = amenity_modifiers(amenities);
    let non_food_pct = (amenity_pct
        + modifiers::sum_i32(rules, state, TargetKind::City, Channel::YieldPercent, &ctx))
    .max(-100);
    if non_food_pct != 0 {
        let food = y.food;
        y = y.scale_percent(non_food_pct);
        y.food = food;
    }

    OpeningYields {
        yields: y,
        amenities,
    }
}

/// Assign up to `city.population` best workable plots within radius 3.
pub fn reassign_citizens(rules: &CompiledRules, world: &mut WorldMut<'_>, city_id: CityId) {
    let Some(city) = world.state().cities().get(city_id) else {
        return;
    };
    let pop = city.population as usize;
    let center = city.plot;
    let owner = city.owner;
    let focus = city.citizen_focus;
    let geom = world.state().board().geometry();

    let mut candidates: Vec<(i32, PlotId)> = city
        .territory
        .iter()
        .copied()
        .filter(|&p| {
            p != center
                && world.state().fallout(p) == 0
                && geom.distance(center, p) <= CITY_WORK_RADIUS
                && world.state().board().terrain(p) != Terrain::Mountain
                && !world
                    .state()
                    .board()
                    .landmark(p)
                    .is_some_and(|s| s.impassable)
                && !world.state().board().has_structure(p)
        })
        .map(|p| {
            let y = plot_yields(rules, world.state(), p, Some(owner));
            let score = score_plot_for_focus(y, focus);
            (score, p)
        })
        .collect();

    // Deterministic sort: highest score first, lowest PlotId tie-break.
    candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let worked: Vec<PlotId> = candidates.into_iter().take(pop).map(|(_, p)| p).collect();
    world.edit_city(city_id, |c| c.worked_plots = worked);
}

#[inline]
fn score_plot_for_focus(y: Yields, focus: CitizenFocus) -> i32 {
    match focus {
        CitizenFocus::Balanced => {
            y.food * 3 + y.production * 3 + y.science * 2 + y.culture * 2 + y.gold + y.faith
        }
        CitizenFocus::Food => y.food * 6 + y.production * 2 + y.total(),
        CitizenFocus::Production => y.production * 6 + y.food * 2 + y.total(),
        CitizenFocus::Gold => y.gold * 6 + y.total(),
        CitizenFocus::Science => y.science * 6 + y.total(),
        CitizenFocus::Culture => y.culture * 6 + y.total(),
        CitizenFocus::Faith => y.faith * 6 + y.total(),
    }
}

/// Food contributed by the improvement alone, in whole units. Flight
/// converts only that difference to tourism, excluding the tile's base yield.
pub(crate) fn improvement_food(
    state: &GameState,
    plot: PlotId,
    def: &c6_rules::ImprovementDef,
) -> i32 {
    let Some(adjacent) = def.food_per_adjacent else {
        return 0;
    };
    let b = state.board();
    b.geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .filter(|&p| b.improvement(p) == Some(adjacent) && !b.is_improvement_pillaged(p))
        .count() as i32
}
