//! City & empire economy: plot/city yields, housing, amenities, citizen assignment,
//! growth, border expansion, production queues, purchasing, trade routes, upgrades, and pillaging.

pub mod actions;
pub mod queue;
pub mod power;
pub mod trade;

use crate::modifiers::{self, EvalContext};
use crate::movement;
use crate::runtime::SimRuntime;
use c6_core::{
    CityId, DistrictKind, EntityId, ImprovementKind, MovementPoints, PlayerId, PlotId, UnitId,
    UnitKind, Yields,
};
use c6_rules::{Channel, CompiledRules, Domain, ResourceClass, StockIds, TargetKind, Terrain};
use c6_state::{
    CitizenFocus, GameState, ProductionItem, ProductionOrder, StandingOrder, Unit,
    WorldMut,
};

pub const CITY_WORK_RADIUS: u32 = 3;

/// Base yields of a single plot (in hundredths).
pub fn plot_yields(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    owner: Option<PlayerId>,
) -> Yields {
    let b = state.board();
    let mut y = b.terrain(plot).base_yields();
    if b.is_hills(plot) {
        y.production += 100;
    }
    y += b.feature(plot).yield_delta();

    if let Some(res_kind) = b.resource(plot) {
        let res = rules.resource(res_kind);
        let revealed = res.reveal_tech.is_none_or(|t| {
            owner
                .and_then(|o| state.players().get(o))
                .is_some_and(|p| p.has_tech(t))
        });
        if revealed {
            y += res.yields;
        }
    }

    if let Some(imp) = b.improvement(plot)
        && !b.is_improvement_pillaged(plot)
    {
        y += rules.improvement(imp).yields;
    }
    y
}

/// City center plot yields: terrain+feature raised to minimum 2 Food / 1 Production.
pub fn city_center_yields(rules: &CompiledRules, state: &GameState, plot: PlotId, owner: PlayerId) -> Yields {
    let mut y = plot_yields(rules, state, plot, Some(owner));
    if y.food < 200 {
        y.food = 200;
    }
    if y.production < 100 {
        y.production = 100;
    }
    y
}

/// Standard Civ VI growth threshold from population `pop` to `pop + 1` (in hundredths).
/// `15 + 8*n + floor(n^1.5)` where `n = pop - 1`.
#[inline]
pub fn food_threshold_hundredths(pop: u16) -> i32 {
    let n = pop.saturating_sub(1) as f64;
    let whole = (15.0 + 8.0 * n + n.powf(1.5)).floor() as i32;
    whole * 100
}

/// Standard Civ VI border expansion culture cost for the `k`-th cultural tile (in hundredths).
/// `10 + floor((6*k)^1.3)`.
#[inline]
pub fn border_culture_cost_hundredths(k: u16) -> i32 {
    let whole = 10 + ((6.0 * k as f64).powf(1.3)).floor() as i32;
    whole * 100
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
    let mut hundredths = water;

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
            hundredths += rules.improvement(imp).housing_hundredths;
        }
    }
    // Declarative modifiers (governments, policies, wonders).
    let ctx = EvalContext::for_city(city.owner, city_id);
    hundredths += modifiers::sum_i32(rules, state, TargetKind::City, Channel::Housing, &ctx) * 100;

    hundredths / 100
}

/// Net amenities (`supply - ceil(pop/2)`).
pub fn city_net_amenities(rules: &CompiledRules, state: &GameState, city_id: CityId) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let demand = (city.population as i32 + 1) / 2;
    let mut supply = city.luxury_amenities as i32;
    for &plot in &city.territory {
        if let Some(kind) = state.board().wonder(plot) {
            supply += rules.wonder(kind).amenities;
        }
    }
    for bi in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(bi) {
            supply += rules.buildings[bi].amenities;
        }
    }
    let ctx = EvalContext::for_city(city.owner, city_id);
    supply += modifiers::sum_i32(rules, state, TargetKind::City, Channel::Amenities, &ctx);
    supply - demand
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
    let Some(city) = state.cities().get(city_id) else {
        return Yields::ZERO;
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
            y += rules.buildings[bi].yields;
        }
    }

    // Completed unpillaged districts adjacency.
    for &did in &city.districts {
        if let Some(d) = state.districts().get(did)
            && d.completed
            && !d.pillaged
        {
            y += district_adjacency_yields(rules, state, d.kind, d.plot);
        }
    }

    // Passive per-citizen yields: +0.5 Science, +0.3 Culture.
    y.science += (city.population as i32) * 50;
    y.culture += (city.population as i32) * 30;

    // Active outgoing trade route yields.
    y += trade::city_trade_route_yields(rules, state, city_id);

    // Pantheon & majority religion follower belief bonuses.
    if let Some(p) = state.players().get(city.owner)
        && let Some(panth) = p.pantheon
    {
        y += rules.belief(panth).yields;
    }
    if let Some(rel_id) = city.majority_religion()
        && let Some(rel) = state.religions().get(rel_id)
    {
        y += rules.belief(rel.follower_belief).yields;
    }

    // Unified declarative flat city yield modifiers (e.g. Urban Planning +1P, God King, Autocracy).
    let ctx = EvalContext::for_city(city.owner, city_id);
    y += modifiers::sum_yields(rules, state, TargetKind::City, Channel::YieldFlat, &ctx);

    // Happiness and loyalty are additive percentage points on non-food yields.
    let (_, amenity_pct) = amenity_modifiers(city_net_amenities(rules, state, city_id));
    let non_food_pct = (amenity_pct
        + modifiers::sum_i32(rules, state, TargetKind::City, Channel::YieldPercent, &ctx)).max(-100);
    if non_food_pct != 0 {
        let food = y.food;
        y = y.scale_percent(non_food_pct);
        y.food = food;
    }

    y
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
                && geom.distance(center, p) <= CITY_WORK_RADIUS
                && world.state().board().terrain(p) != Terrain::Mountain
                && world.state().board().district(p).is_none()
                && world.state().board().wonder(p).is_none()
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

/// Production cost in hundredths for `item` for `player_id`.
pub fn production_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    item: ProductionItem,
) -> i32 {
    let player = state.players().get(player_id);
    match item {
        ProductionItem::RepairDistrict(id) => state.districts().get(id).map_or(0, |d| {
            production_cost_hundredths(rules, state, player_id,
                ProductionItem::District {kind: d.kind, plot: d.plot}) / 4
        }),
        ProductionItem::RepairBuilding(kind) => rules.building(kind).cost.max(1) * 25,
        ProductionItem::Unit(kind) => {
            let def = rules.unit(kind);
            let built = player.map_or(0, |p| p.unit_built_count(kind)) as i32;
            (def.cost + def.cost_progression * built).max(1) * 100
        }
        ProductionItem::Building(kind) => rules.building(kind).cost.max(1) * 100,
        ProductionItem::District { kind, .. } => {
            let base = rules.district(kind).cost.max(1);
            // District cost scales 1x..5x with tech/civic completion fraction.
            let prog_pct = player.map_or(0, |p| {
                let tech_pct = (p.techs.count() * 100) / rules.techs.len().max(1) as u32;
                let civic_pct = (p.civics.count() * 100) / rules.civics.len().max(1) as u32;
                tech_pct.max(civic_pct) as i32
            });
            let scaled = base * (100 + prog_pct * 4) / 100;
            scaled.max(1) * 100
        }
        ProductionItem::Wonder { kind, .. } => rules.wonder(kind).cost.max(1) * 100,
        ProductionItem::Project(kind) => rules.project(kind).cost.max(1) * 100,
    }
}

/// Gold purchase cost in hundredths (`4x` production cost, discounted by modifiers).
pub fn gold_purchase_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
) -> Option<i64> {
    match item {
        ProductionItem::Unit(_) | ProductionItem::Building(_) => {
            let owner = state.cities().get(city_id)?.owner;
            let prod = production_cost_hundredths(rules, state, owner, item) as i64;
            let ctx = EvalContext::for_city(owner, city_id);
            let disc = modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::PurchaseDiscountPercent,
                &ctx,
            )
            .clamp(0, 80) as i64;
            Some((prod * 4 * (100 - disc)) / 100)
        }
        _ => None,
    }
}

/// Check if `city_id` is legally allowed to produce/queue `item`.
pub fn can_produce(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
) -> Result<(), &'static str> {
    let city = state.cities().get(city_id).ok_or("unknown city")?;
    let player = state.players().get(city.owner).ok_or("unknown owner")?;

    let prerequisites_met = |def: &c6_rules::BuildingDef| {
        def.prereq_building.is_none_or(|b| city.has_operating_building(b)
            || def.alternative_prereqs.iter().any(|&k| city.has_operating_building(k)))
    };
    match item {
        ProductionItem::Unit(kind) if kind.index() >= rules.units.len() => Err("unknown unit"),
        ProductionItem::Building(kind) if kind.index() >= rules.buildings.len() => Err("unknown building"),
        ProductionItem::District {kind, ..} if kind.index() >= rules.districts.len() => Err("unknown district"),
        ProductionItem::Wonder {kind, ..} if kind.index() >= rules.wonders.len() => Err("unknown wonder"),
        ProductionItem::Project(kind) if kind.index() >= rules.projects.len() => Err("unknown project"),
        ProductionItem::RepairDistrict(id) => {
            if state.districts().get(id).is_some_and(|d| d.city == city_id && d.pillaged) {
                Ok(())
            } else { Err("no pillaged district in this city") }
        }
        ProductionItem::RepairBuilding(kind) => {
            let def = rules.buildings.get(kind.index()).ok_or("unknown building")?;
            if !city.pillaged_buildings.contains(kind.index()) {
                return Err("building is not pillaged");
            }
            if !city.districts.iter().any(|&id| state.districts().get(id)
                .is_some_and(|d| d.kind == def.district && d.completed && !d.pillaged)) {
                return Err("repair district first");
            }
            if !prerequisites_met(def) {
                return Err("repair prerequisite first");
            }
            Ok(())
        }
        ProductionItem::Unit(kind) => {
            let def = rules.unit(kind);
            if def.cost <= 0 || def.flags.untrainable
                || (def.flags.unique && !player.unique_units.contains(kind.index())) {
                return Err("unit cannot be trained via production");
            }
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            if let Some(c) = def.prereq_civic
                && !player.has_civic(c)
            {
                return Err("missing prerequisite civic");
            }
            if let Some(obs) = def.obsolete_tech
                && player.has_tech(obs)
            {
                return Err("unit is obsolete");
            }
            if def.population_cost > 0 && city.population <= def.population_cost as u16 {
                return Err("city population too low");
            }
            if let Some(res) = def.prereq_resource
                && def.resource_cost > 0
                && player.strategic_amount(res) < def.resource_cost as i32
            {
                return Err("insufficient strategic resource");
            }
            if def.domain == Domain::Sea {
                let has_coast_or_harbor = state.board().is_coastal_land(city.plot)
                    || city.districts.iter().any(|&did| {
                        state.districts().get(did).is_some_and(|d| {
                            d.completed && rules.district(d.kind).coastal_only
                        })
                    });
                if !has_coast_or_harbor {
                    return Err("naval unit requires coastal city or harbor");
                }
            }
            Ok(())
        }
        ProductionItem::Building(kind) => {
            let def = rules.building(kind);
            if def.unique && !player.unique_buildings.contains(kind.index()) {
                return Err("unique building unavailable");
            }
            if def.excludes.iter().any(|&other| city.has_building(other)) {
                return Err("mutually exclusive building");
            }
            if def.worship && city.majority_religion().is_none() {
                return Err("worship building requires a religion");
            }
            if def.palace || def.cost <= 0 {
                return Err("building cannot be constructed");
            }
            if def.plant.is_some() && city.buildings.iter_ones().any(|i| rules.buildings[i].plant.is_some()) {
                return Err("city already has a power plant");
            }
            if city.has_building(kind) {
                return Err("building already constructed");
            }
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            if let Some(c) = def.prereq_civic
                && !player.has_civic(c)
            {
                return Err("missing prerequisite civic");
            }
            if !prerequisites_met(def) {
                return Err("missing prerequisite building");
            }
            let has_dist = city.districts.iter().any(|&did| {
                state
                    .districts()
                    .get(did)
                    .is_some_and(|d| d.kind == def.district && d.completed && !d.pillaged)
            });
            if !has_dist {
                return Err("missing required district");
            }
            Ok(())
        }
        ProductionItem::District { kind, plot } => {
            let def = rules.district(kind);
            if def.unique && !player.unique_districts.contains(kind.index()) {
                return Err("unique district unavailable");
            }
            if def.cost == 0 {
                return Err("cannot construct city center");
            }
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            if let Some(c) = def.prereq_civic
                && !player.has_civic(c)
            {
                return Err("missing prerequisite civic");
            }
            if plot.index() < state.board().plot_count()
                && let Some(id) = state.board().district(plot)
                && let Some(d) = state.districts().get(id)
                && d.city == city_id && d.kind == kind && !d.completed && !d.pillaged {
                return Ok(());
            }
            if city
                .districts
                .iter()
                .any(|&did| state.districts().get(did).is_some_and(|d| d.kind == kind))
            {
                return Err("district already exists in city");
            }
            if def.specialty {
                let cap = 1 + (city.population.saturating_sub(1) as usize) / 3;
                let existing = city
                    .districts
                    .iter()
                    .filter(|&&did| {
                        state
                            .districts()
                            .get(did)
                            .is_some_and(|d| rules.district(d.kind).specialty)
                    })
                    .count();
                if existing >= cap {
                    return Err("city at specialty district capacity");
                }
            }
            if !city.territory.contains(&plot)
                || state.board().geometry().distance(city.plot, plot) > CITY_WORK_RADIUS
            {
                return Err("plot outside city workable range");
            }
            if plot == city.plot
                || state.board().district(plot).is_some()
                || state.board().wonder(plot).is_some()
            {
                return Err("plot already occupied");
            }
            if state.board().natural_wonder(plot).is_some() {
                return Err("natural wonder tile");
            }
            use c6_rules::DistrictRole;
            let b = state.board();
            let adj = b.geometry().is_adjacent(city.plot, plot);
            match def.role {
                DistrictRole::Encampment if adj => return Err("encampment adjacent to center"),
                DistrictRole::Aqueduct if !adj || !(b.has_fresh_water(plot)
                    || b.geometry().neighbors_raw(plot).into_iter().filter_map(PlotId::into_option)
                        .any(|n| b.terrain(n) == Terrain::Mountain)) => return Err("aqueduct needs water and city center"),
                DistrictRole::Dam if b.feature(plot) != c6_rules::Feature::Floodplains
                    || !b.has_any_river(plot) => return Err("dam requires river floodplains"),
                DistrictRole::Canal if b.is_hills(plot) || b.geometry().neighbors_raw(plot)
                    .into_iter().filter_map(PlotId::into_option)
                    .filter(|&n| b.is_navigable_water(n) || state.city_at_plot(n).is_some()).count() < 2
                    => return Err("canal needs two water or city neighbors"),
                DistrictRole::Government if player.cities.iter().filter_map(|&c| state.cities().get(c))
                    .flat_map(|c| &c.districts).any(|&id| state.districts().get(id)
                        .is_some_and(|d| d.kind == kind)) => return Err("one government plaza per empire"),
                _ => {}
            }
            if def.coastal_only {
                if state.board().terrain(plot) != Terrain::Coast {
                    return Err("coastal district must be placed on Coast");
                }
            } else if !state.board().is_passable_land(plot) {
                return Err("district requires passable land");
            }
            Ok(())
        }
        ProductionItem::Wonder { kind, plot } => {
            let def = rules.wonder(kind);
            if state.wonder_city(kind).is_some() {
                return Err("wonder already built");
            }
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            if let Some(c) = def.prereq_civic
                && !player.has_civic(c)
            {
                return Err("missing prerequisite civic");
            }
            let b = state.board();
            if !city.territory.contains(&plot)
                || b.geometry().distance(city.plot, plot) > CITY_WORK_RADIUS
                || b.natural_wonder(plot).is_some()
                || plot == city.plot
                || state.board().district(plot).is_some()
                || state.board().wonder(plot).is_some()
            {
                return Err("invalid wonder plot");
            }
            let surface = b.terrain(plot) as u8 + 8 * u8::from(b.is_hills(plot));
            if (def.terrain_mask == 0 && !b.is_passable_land(plot))
                || (def.terrain_mask != 0 && def.terrain_mask & (1 << surface) == 0)
                || (def.feature_mask != 0 && def.feature_mask & (1 << b.feature(plot) as u8) == 0)
                || (def.coastal && !b.is_coastal_land(plot))
                || (def.river && !b.has_any_river(plot))
                || def.requires.iter().any(|&building| !city.has_operating_building(building)) {
                return Err("wonder site requirements not met");
            }
            let neighbors = || b.geometry().neighbors_raw(plot).into_iter().filter_map(PlotId::into_option);
            if (def.mountain && !neighbors().any(|p| b.terrain(p) == Terrain::Mountain))
                || def.adjacent_resource.is_some_and(|r| !neighbors().any(|p| b.resource(p) == Some(r)))
                || def.adjacent_improvement.is_some_and(|i| !neighbors().any(|p| b.improvement(p) == Some(i)))
                || def.adjacent_district.is_some_and(|k| !neighbors().any(|p| b.district(p)
                    .and_then(|id| state.districts().get(id))
                    .is_some_and(|d| d.kind == k && d.completed && !d.pillaged))) {
                return Err("missing wonder adjacency");
            }
            Ok(())
        }
        ProductionItem::Project(kind) => {
            let def = rules.project(kind);
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            let has_dist = city.districts.iter().any(|&did| {
                state
                    .districts()
                    .get(did)
                    .is_some_and(|d| d.kind == def.district && d.completed && !d.pillaged)
            });
            if !has_dist {
                return Err("missing required district for project");
            }
            if def.is_space_race && player.space_stage + 1 != def.space_stage {
                return Err("must complete earlier space race project first");
            }
            Ok(())
        }
    }
}

/// Faith purchase validation & cost for religious units (Missionary, Apostle).
pub fn faith_purchase_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    unit_kind: UnitKind,
) -> Result<i64, &'static str> {
    let city = state.cities().get(city_id).ok_or("unknown city")?;
    let def = rules.units.get(unit_kind.index()).ok_or("unknown faith unit")?;
    let p = state.players().get(city.owner).ok_or("unknown player")?;
    if def.prereq_tech.is_some_and(|t| !p.has_tech(t))
        || def.prereq_civic.is_some_and(|c| !p.has_civic(c))
        || (def.flags.unique && !p.unique_units.contains(unit_kind.index())) {
        return Err("missing faith purchase prerequisite");
    }
    if def.faith_cost <= 0 {
        return Err("unit cannot be purchased with faith");
    }
    if def.religious_strength > 0 {
        let has_holy_site = city.districts.iter().any(|&did| {
            state
                .districts()
                .get(did)
                .is_some_and(|d| d.completed && !d.pillaged && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite)
        });
        if !has_holy_site {
            return Err("requires completed Holy Site");
        }
        if city.majority_religion().is_none() {
            return Err("city has no majority religion");
        }
    }
    Ok((def.faith_cost as i64 + p.unit_built_count(unit_kind) as i64 * def.cost_progression as i64) * 100)
}

/// Complete a produced or purchased item for `city_id`.
pub fn complete_item(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    item: ProductionItem,
) {
    let Some(city) = world.state().cities().get(city_id) else {
        return;
    };
    let owner = city.owner;
    let city_plot = city.plot;

    match item {
        ProductionItem::RepairDistrict(id) => world.edit_district(id, |d| d.pillaged = false),
        ProductionItem::RepairBuilding(kind) => world.add_city_building(city_id, kind),
        ProductionItem::Unit(kind) => {
            let def = rules.unit(kind);
            if def.population_cost > 0 {
                world.edit_city(city_id, |c| {
                    c.population = c.population.saturating_sub(def.population_cost as u16).max(1);
                });
            }
            let spawn_plot = choose_spawn_plot(rules, world.state(), runtime, owner, kind, city_plot);
            let extra_charges = if def.flags.can_improve {
                let ctx = EvalContext::for_player(owner);
                modifiers::sum_i32(rules, world.state(), TargetKind::Player, Channel::BuilderCharges, &ctx)
                    .max(0) as u8
            } else {
                0
            };
            let max_mp = MovementPoints::from_whole(def.base_movement as u32);
            let unit_religion = if def.flags.can_spread_religion {
                world
                    .state()
                    .cities()
                    .get(city_id)
                    .and_then(|c| c.majority_religion())
            } else {
                None
            };
            world.spawn_unit(Unit {
                id: UnitId::NONE,
                owner,
                kind,
                plot: spawn_plot,
                hp: Unit::MAX_HP,
                movement: max_mp,
                movement_start: max_mp,
                has_moved: false,
                attacks_remaining: if def.is_combat() { 1 } else { 0 },
                charges: def.charges.saturating_add(extra_charges),
                xp: 0,
                level: 0,
                promotions: c6_core::BitMask64::EMPTY,
                fortified_turns: 0,
                embarked: false,
                standing_order: StandingOrder::None,
                acted_this_turn: false,
                religion: unit_religion,
            });
            if let Some(p) = world.player_mut(owner) {
                if let Some(resource) = def.prereq_resource {
                    let stock = &mut p.strategic_stock[resource.index()];
                    *stock = (*stock - def.resource_cost as i32).max(0);
                }
                if let Some(slot) = p.unit_counts.get_mut(kind.index()) {
                    *slot = slot.saturating_add(1);
                }
                if def.melee > p.highest_melee_strength {
                    p.highest_melee_strength = def.melee;
                }
                if def.ranged > p.highest_ranged_strength {
                    p.highest_ranged_strength = def.ranged;
                }
            }
        }
        ProductionItem::Building(kind) => {
            let bdef = rules.building(kind);
            world.add_city_building(city_id, kind);
            if bdef.outer_defense_hp > 0 {
                world.edit_city(city_id, |c| {
                    let add = bdef.outer_defense_hp as i16;
                    c.outer_max_hp = c.outer_max_hp.saturating_add(add);
                    c.outer_hp = c.outer_hp.saturating_add(add);
                });
            }
        }
        ProductionItem::District { kind, plot } => {
            let id = queue::reserve_district(rules, world, city_id, kind, plot);
            world.edit_district(id, |d| d.completed = true);
            if rules.district(kind).specialty {
                crate::progression::ages::record(world, owner, crate::progression::ages::Moment::SpecialtyDistrict);
            }
        }
        ProductionItem::Wonder { kind, plot } => {
            world.set_improvement(plot, ImprovementKind::NONE);
            world.complete_wonder(kind, city_id, plot);
            reassign_citizens(rules, world, city_id);
            crate::progression::ages::record(world, owner, crate::progression::ages::Moment::Wonder);
        }
        ProductionItem::Project(kind) => {
            let pdef = rules.project(kind);
            if pdef.is_space_race
                && let Some(p) = world.player_mut(owner)
                && p.space_stage < pdef.space_stage
            {
                p.space_stage = pdef.space_stage;
            }
        }
    }
}

fn choose_spawn_plot(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    owner: PlayerId,
    kind: UnitKind,
    city_plot: PlotId,
) -> PlotId {
    let def = rules.unit(kind);
    let can_stand = |p: PlotId| -> bool {
        let terrain_ok = match def.domain {
            Domain::Land => state.board().is_passable_land(p),
            Domain::Sea => state.board().is_navigable_water(p) || p == city_plot,
            Domain::Air => true,
        };
        terrain_ok
            && !movement::has_friendly_formation_conflict(
                rules,
                state,
                runtime,
                owner,
                def.formation,
                p,
                None,
            )
    };
    if can_stand(city_plot) {
        return city_plot;
    }
    for n in state.board().geometry().neighbors_raw(city_plot) {
        if let Some(p) = n.into_option()
            && can_stand(p)
        {
            return p;
        }
    }
    city_plot
}

/// Settle one city's start-of-turn economy in exact Civ VI order:
/// (a) Production -> (b) Growth -> (c) Border Expansion -> (d) Citizens -> (e) Combat Restore.
pub fn settle_city_activation(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
) -> Option<ProductionItem> {
    let yields = city_yields(rules, world.state(), city_id);
    let owner = world.state().cities().get(city_id)?.owner;
    let mut completed_item = None;

    // (a) Production.
    discard_invalid_orders(rules, world, city_id);
    if let Some(active) = world.state().cities().get(city_id).and_then(|c| c.active_order().copied()) {
        let mut item_pct = 0i32;
        let mut ctx = EvalContext::for_city(owner, city_id);
        let channel = match active.item {
            ProductionItem::Unit(uk) => {
                ctx.target_unit_kind = Some(uk);
                Some(Channel::UnitProductionPercent)
            }
            ProductionItem::Building(_) => Some(Channel::BuildingProductionPercent),
            ProductionItem::District { .. } => Some(Channel::DistrictProductionPercent),
            ProductionItem::Wonder { .. } => Some(Channel::WonderProductionPercent),
            ProductionItem::Project(_) | ProductionItem::RepairDistrict(_)
            | ProductionItem::RepairBuilding(_) => None,
        };
        if let Some(ch) = channel {
            item_pct += modifiers::sum_i32(rules, world.state(), TargetKind::City, ch, &ctx);
        }
        let prod_gain = ((yields.production as i64 * (100 + item_pct as i64)) / 100).max(0) as i32;
        completed_item = apply_production(rules, world, runtime, city_id, prod_gain);
    }

    // (b) Growth (re-read housing/amenities after any building completion).
    let (pop, housing, net_amen) = {
        let c = world.state().cities().get(city_id).unwrap();
        (
            c.population,
            city_housing(rules, world.state(), city_id),
            city_net_amenities(rules, world.state(), city_id),
        )
    };
    let surplus = yields.food - (pop as i32) * 200;
    let delta_food = if surplus > 0 {
        let (amen_g, _) = amenity_modifiers(net_amen);
        let house_g = housing_growth_percent(housing, pop);
        let after_amen = ((surplus as i64) * (100 + amen_g as i64).max(0)) / 100;
        let growth = modifiers::sum_i32(rules, world.state(), TargetKind::City,
            Channel::GrowthPercent, &EvalContext::for_city(owner, city_id));
        ((after_amen * house_g as i64 * (100 + growth as i64).max(0)) / 10_000) as i32
    } else {
        surplus
    };
    let mut pop_changed = credit_food(world, city_id, delta_food);

    // (c) Border expansion.
    let mut expand_border = false;
    world.edit_city(city_id, |c| {
        c.culture_stored = c.culture_stored.saturating_add(yields.culture.max(0));
        let cost = border_culture_cost_hundredths(c.culture_border_count);
        if c.culture_stored >= cost {
            c.culture_stored -= cost;
            expand_border = true;
        }
    });
    if expand_border {
        if let Some(plot) = pick_border_expansion_plot(rules, world.state(), city_id) {
            world.claim_plot_for_city(city_id, plot);
            world.edit_city(city_id, |c| {
                c.culture_border_count = c.culture_border_count.saturating_add(1);
            });
            pop_changed = true;
        }
    }

    // (d) Citizen reassignment if pop or borders changed.
    if pop_changed || world.state().cities().get(city_id).is_some_and(|c| c.worked_plots.is_empty()) {
        reassign_citizens(rules, world, city_id);
    }

    // (e) Combat readiness restore.
    world.edit_city(city_id, |c| {
        c.ranged_attack_used = false;
    });

    completed_item
}

/// Verified Civ VI border picker: lowest score wins among unowned plots adjacent to city territory within range 5.
fn pick_border_expansion_plot(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> Option<PlotId> {
    let city = state.cities().get(city_id)?;
    let b = state.board();
    let geom = b.geometry();
    let mut best: Option<(i32, PlotId)> = None;

    for &tp in &city.territory {
        for n in geom.neighbors_raw(tp) {
            let Some(p) = n.into_option() else { continue };
            if b.owner(p).is_some() {
                continue;
            }
            let dist = geom.distance(city.plot, p);
            if dist == 0 || dist > 5 {
                continue;
            }
            let mut score = (dist as i32) * 100;
            if b.terrain(p).is_water() {
                score += 25;
            }
            if b.resource(p).is_some() {
                score -= 105;
            }
            if b.natural_wonder(p).is_some() {
                score -= 105;
            }
            if b.improvement(p).is_some() {
                score -= 5;
            }
            let y = plot_yields(rules, state, p, Some(city.owner));
            score -= y.total() / 100;
            if best.is_none_or(|(bs, bp)| (score, p) < (bs, bp)) {
                best = Some((score, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Reconcile luxury amenities for a player: each unique improved luxury gives +1 amenity to up to 4 cities.
pub fn reconcile_luxury_amenities(rules: &CompiledRules, world: &mut WorldMut<'_>) {
    let player_ids: Vec<PlayerId> = world
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id)
        .collect();

    for pid in player_ids {
        let mut unique_lux = c6_core::BitMask64::EMPTY;
        let cities: Vec<CityId> = world
            .state()
            .players()
            .get(pid)
            .map(|p| p.cities.clone())
            .unwrap_or_default();
        if cities.is_empty() {
            continue;
        }
        let b = world.state().board();
        for &cid in &cities {
            let Some(c) = world.state().cities().get(cid) else {
                continue;
            };
            for &p in &c.territory {
                if let Some(res) = b.resource(p) {
                    let rdef = rules.resource(res);
                    if rdef.class == ResourceClass::Luxury
                        && (p == c.plot || b.district(p).is_some()
                            || (b.improvement(p) == Some(rdef.improvement)
                                && !b.is_improvement_pillaged(p)))
                    {
                        unique_lux.insert(res.index());
                    }
                }
            }
        }
        let lux_count = unique_lux.count() as i16;
        // Distribute +1 per unique luxury to up to 4 cities (simple deterministic order).
        for (idx, &cid) in cities.iter().enumerate() {
            let bonus = if idx < 4 { lux_count } else { 0 };
            world.edit_city(cid, |c| c.luxury_amenities = bonus);
        }
    }
}

/// Collect per-turn strategic resources from improved deposits for `actor`.
pub fn collect_strategic_resources(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let cities: Vec<CityId> = world
        .state()
        .players()
        .get(actor)
        .map(|p| p.cities.clone())
        .unwrap_or_default();
    let mut gains = vec![0i32; rules.resources.len()];
    {
        let state = world.state();
        let Some(player) = state.players().get(actor) else {
            return;
        };
        let b = state.board();
        for &cid in &cities {
            let Some(c) = state.cities().get(cid) else {
                continue;
            };
            for &p in &c.territory {
                if let Some(res) = b.resource(p) {
                    let rdef = rules.resource(res);
                    if rdef.class == ResourceClass::Strategic
                        && rdef.reveal_tech.is_none_or(|t| player.has_tech(t))
                        && (p == c.plot || b.district(p).is_some()
                            || (b.improvement(p) == Some(rdef.improvement)
                                && !b.is_improvement_pillaged(p)))
                    {
                        gains[res.index()] += rdef.extraction;
                    }
                }
            }
        }
    }
    if let Some(p) = world.player_mut(actor) {
        for (i, &g) in gains.iter().enumerate() {
            if g > 0 {
                p.strategic_stock[i] = (p.strategic_stock[i] + g).min(50);
            }
        }
    }
}

/// Check if a builder can build `improvement` on its current plot.
pub fn can_build_improvement(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    builder_id: UnitId,
    kind: ImprovementKind,
) -> Result<PlotId, &'static str> {
    let unit = state.units().get(builder_id).ok_or("unknown unit")?;
    if unit.owner != actor {
        return Err("unit not owned");
    }
    let udef = rules.unit(unit.kind);
    if !udef.flags.can_improve || unit.charges == 0 || unit.movement.is_zero() {
        return Err("unit cannot build improvement");
    }
    let player = state.players().get(actor).ok_or("unknown player")?;
    let idef = rules.improvement(kind);
    if let Some(t) = idef.prereq_tech
        && !player.has_tech(t)
    {
        return Err("missing prerequisite technology");
    }
    if let Some(c) = idef.prereq_civic
        && !player.has_civic(c)
    {
        return Err("missing prerequisite civic");
    }
    let plot = unit.plot;
    let b = state.board();
    if b.owner(plot) != Some(actor) {
        return Err("plot must be inside own territory");
    }
    if b.district(plot).is_some() || b.wonder(plot).is_some() || b.improvement(plot).is_some() {
        return Err("plot already has improvement or district");
    }
    if idef.requires_resource && !b.resource(plot).is_some_and(|r| rules.resource(r).improvement == kind) {
        return Err("missing resource");
    }
    if idef.requires_hills && !b.is_hills(plot) {
        // Mines can also be built on flat tiles if the tile has a mine resource (iron/diamonds).
        let res_ok = b
            .resource(plot)
            .is_some_and(|rk| rules.resource(rk).improvement == kind);
        if !res_ok {
            return Err("improvement requires hills");
        }
    }
    let tbit = 1u8 << (b.terrain(plot) as u8);
    if (idef.allowed_terrains & tbit) == 0 {
        return Err("invalid terrain for improvement");
    }
    Ok(plot)
}

pub fn apply_build_improvement(
    world: &mut WorldMut<'_>,
    builder_id: UnitId,
    plot: PlotId,
    kind: ImprovementKind,
) {
    world.set_improvement(plot, kind);
    consume_builder_charge(world, builder_id);
}

pub fn consume_builder_charge(world: &mut WorldMut<'_>, builder_id: UnitId) {
    let mut remove = false;
    world.edit_unit(builder_id, |u| {
        u.charges = u.charges.saturating_sub(1);
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
        if u.charges == 0 {
            remove = true;
        }
    });
    if remove {
        world.remove_unit(builder_id);
    }
}

/// Set default production order for a newly founded city (helper for initial setup).
pub fn default_opening_order(rules: &CompiledRules, state: &GameState, city_id: CityId, ids: StockIds) -> ProductionOrder {
    let owner = state.cities().get(city_id).unwrap().owner;
    let item = ProductionItem::Unit(ids.warrior);
    let cost = production_cost_hundredths(rules, state, owner, item);
    ProductionOrder {
        item,
        progress: 0,
        cost,
    }
}

/// Credit production from either a turn or a one-time harvest, consuming overflow once.
pub fn credit_production(
    rules: &CompiledRules, world: &mut WorldMut<'_>, runtime: &SimRuntime,
    city_id: CityId, gain: i32,
) -> Option<ProductionItem> {
    discard_invalid_orders(rules, world, city_id);
    apply_production(rules, world, runtime, city_id, gain)
}

fn discard_invalid_orders(rules: &CompiledRules, world: &mut WorldMut<'_>, city_id: CityId) {
    // Queued orders may become illegal after pillage, capture, obsolescence or a rival wonder.
    while let Some(order) = world.state().cities().get(city_id).and_then(|c| c.active_order()) {
        if can_produce(rules, world.state(), city_id, order.item).is_ok() {
            break;
        }
        world.edit_city(city_id, |c| { c.queue.remove(0); });
    }
}

fn apply_production(
    rules: &CompiledRules, world: &mut WorldMut<'_>, runtime: &SimRuntime, city_id: CityId, gain: i32,
) -> Option<ProductionItem> {
    let mut finished = None;
    world.edit_city(city_id, |c| {
        c.production_overflow = c.production_overflow.saturating_add(gain);
        if let Some(order) = c.queue.first_mut() {
            order.progress = order.progress.saturating_add(std::mem::take(&mut c.production_overflow));
            if order.progress >= order.cost {
                c.production_overflow = order.progress - order.cost;
                finished = Some(c.queue.remove(0).item);
            }
        }
    });
    if let Some(item) = finished {
        complete_item(rules, world, runtime, city_id, item);
    }
    finished
}

pub fn credit_food(world: &mut WorldMut<'_>, city_id: CityId, delta_food: i32) -> bool {
    let mut pop_changed = false;
    world.edit_city(city_id, |c| {
        c.food_stored = c.food_stored.saturating_add(delta_food);
        let thresh = food_threshold_hundredths(c.population);
        if c.food_stored >= thresh {
            c.food_stored -= thresh;
            c.population = c.population.saturating_add(1);
            let next_thresh = food_threshold_hundredths(c.population);
            c.food_stored = c.food_stored.min(next_thresh - 1);
            pop_changed = true;
        } else if c.food_stored < 0 {
            if c.population > 1 {
                c.population -= 1;
                let prev_thresh = food_threshold_hundredths(c.population);
                c.food_stored = (prev_thresh + c.food_stored).max(0);
                pop_changed = true;
            } else {
                c.food_stored = 0;
            }
        }
    });

    pop_changed
}
