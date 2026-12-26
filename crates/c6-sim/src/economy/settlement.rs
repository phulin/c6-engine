//! City activation, growth, borders, production progress and empire resource collection.

use super::{
    amenity_modifiers, can_produce, city_housing, city_net_amenities, complete_item,
    housing_growth_percent, plot_yields, reassign_citizens,
};
use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::EntityId;
use c6_core::{CityId, PlayerId, PlotId};
use c6_rules::{Channel, CompiledRules, ResourceClass, TargetKind};
use c6_state::{GameState, ProductionItem, WorldMut};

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

/// Settle one city's start-of-turn economy in exact Civ VI order:
/// (a) Production -> (b) Growth -> (c) Border Expansion -> (d) Citizens -> (e) Combat Restore.
pub fn settle_city_activation(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
) -> Option<ProductionItem> {
    let opening = super::opening_yields(
        &mut modifiers::YieldBatch::new(rules, world.state()),
        city_id,
    );
    settle_opening(rules, world, runtime, city_id, opening)
}

/// Use the same pre-research yields that were credited to the empire.
/// Completed production can still change housing and population before growth.
pub(crate) fn settle_opening(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    opening: super::OpeningYields,
) -> Option<ProductionItem> {
    let yields = opening.yields;
    let owner = world.state().cities().get(city_id)?.owner;
    let mut completed_item = None;

    // (a) Production.
    if world.state().cities().get(city_id)?.production_salvage > 0 {
        world.edit_city(city_id, |c| {
            c.production_overflow = c
                .production_overflow
                .saturating_add(std::mem::take(&mut c.production_salvage));
        });
    }
    discard_invalid_orders(rules, world, city_id);
    if let Some(active) = world
        .state()
        .cities()
        .get(city_id)
        .and_then(|c| c.active_order().copied())
    {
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
            ProductionItem::Project(kind) => {
                if rules.project(kind).space.is_some() {
                    item_pct += modifiers::sum_i32(
                        rules,
                        world.state(),
                        TargetKind::City,
                        Channel::SpaceProductionPercent,
                        &ctx,
                    );
                }
                Some(Channel::ProjectProductionPercent)
            }
            ProductionItem::RepairDistrict(_) | ProductionItem::RepairBuilding(_) => None,
        };
        if let Some(ch) = channel {
            item_pct += modifiers::sum_i32(rules, world.state(), TargetKind::City, ch, &ctx);
        }
        let prod_gain = ((yields.production as i64 * (100 + item_pct as i64)) / 100).max(0) as i32;
        completed_item = apply_production(rules, world, runtime, city_id, prod_gain);
    }

    // (b) Growth (re-read housing/amenities after any building completion).
    let (pop, housing, net_amen) = {
        let c = world.state().cities().get(city_id)?;
        (
            c.population,
            city_housing(rules, world.state(), city_id),
            if completed_item.is_some() {
                city_net_amenities(rules, world.state(), city_id)
            } else {
                opening.amenities
            },
        )
    };
    let surplus = yields.food - (pop as i32) * 200;
    let delta_food = if surplus > 0 {
        let (amen_g, _) = amenity_modifiers(net_amen);
        let house_g = housing_growth_percent(housing, pop);
        let after_amen = ((surplus as i64) * (100 + amen_g as i64).max(0)) / 100;
        let growth = modifiers::sum_i32(
            rules,
            world.state(),
            TargetKind::City,
            Channel::GrowthPercent,
            &EvalContext::for_city(owner, city_id),
        );
        ((after_amen * house_g as i64 * (100 + growth as i64).max(0)) / 10_000) as i32
    } else {
        surplus
    };
    let mut pop_changed = credit_food(world, city_id, delta_food);

    // (c) Border expansion.
    let border_pct = modifiers::sum_i32(
        rules,
        world.state(),
        TargetKind::City,
        Channel::BorderGrowthPercent,
        &EvalContext::for_city(owner, city_id),
    );
    let border_culture = yields.culture.max(0) * (100 + border_pct) / 100;
    let mut expand_border = false;
    world.edit_city(city_id, |c| {
        c.culture_stored = c.culture_stored.saturating_add(border_culture);
        let cost = border_culture_cost_hundredths(c.culture_border_count);
        if c.culture_stored >= cost {
            c.culture_stored -= cost;
            expand_border = true;
        }
    });
    if expand_border {
        if let Some(plot) = pick_border_expansion_plot(rules, world.state(), city_id) {
            world.claim_plot_for_city(city_id, plot);
            crate::world::barbarians::annex_camp(rules, world, plot);
            world.edit_city(city_id, |c| {
                c.culture_border_count = c.culture_border_count.saturating_add(1);
            });
            pop_changed = true;
        }
    }

    // (d) Citizen reassignment if pop or borders changed.
    if pop_changed
        || world
            .state()
            .cities()
            .get(city_id)
            .is_some_and(|c| c.worked_plots.is_empty())
    {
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
                        && (p == c.plot
                            || b.district(p).is_some()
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
pub fn collect_strategic_resources(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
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
                        && (p == c.plot
                            || b.district(p).is_some()
                            || (b.improvement(p) == Some(rdef.improvement)
                                && !b.is_improvement_pillaged(p)))
                    {
                        gains[res.index()] += rdef.extraction;
                    }
                }
            }
        }
    }
    if let Some(mut p) = world.player_mut(actor) {
        for (i, &g) in gains.iter().enumerate() {
            if g > 0 {
                p.strategic_stock[i] = (p.strategic_stock[i] + g).min(50);
            }
        }
    }
}

/// Credit production from either a turn or a one-time harvest, consuming overflow once.
pub fn credit_production(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    gain: i32,
) -> Option<ProductionItem> {
    discard_invalid_orders(rules, world, city_id);
    apply_production(rules, world, runtime, city_id, gain)
}

fn discard_invalid_orders(rules: &CompiledRules, world: &mut WorldMut<'_>, city_id: CityId) {
    // Queued orders may become illegal after pillage, capture, obsolescence or a rival wonder.
    while let Some(order) = world
        .state()
        .cities()
        .get(city_id)
        .and_then(|c| c.active_order())
    {
        if can_produce(rules, world.state(), city_id, order.item).is_ok() {
            break;
        }
        super::queue::suspend(world, *order);
        world.edit_city(city_id, |c| {
            c.queue.remove(0);
        });
        super::queue::activate_front(rules, world, city_id);
    }
}

fn apply_production(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    gain: i32,
) -> Option<ProductionItem> {
    // BuildQueue checks the current project cost when crediting production.
    // Research can increase that cost while an order is in progress.
    let updated_cost = world.state().cities().get(city_id).and_then(|c| {
        let order = c.active_order()?;
        let ProductionItem::Project(kind) = order.item else {
            return None;
        };
        rules.project(kind).progress_target_percent?;
        Some(super::production_cost_hundredths(
            rules,
            world.state(),
            c.owner,
            order.item,
        ))
    });
    let mut finished = None;
    world.edit_city(city_id, |c| {
        c.production_overflow = c.production_overflow.saturating_add(gain);
        if let Some(order) = c.queue.first_mut() {
            if let Some(cost) = updated_cost {
                order.cost = cost;
            }
            order.progress = order
                .progress
                .saturating_add(std::mem::take(&mut c.production_overflow));
            if order.progress >= order.cost {
                c.production_overflow = order.progress - order.cost;
                finished = Some(c.queue.remove(0).item);
            }
        }
    });
    if let Some(item) = finished {
        complete_item(rules, world, runtime, city_id, item);
        super::queue::activate_front(rules, world, city_id);
        if let ProductionItem::Unit(kind) = item
            && rules.unit(kind).domain == c6_rules::Domain::Sea
            && let Some(city) = world.state().cities().get(city_id)
            && modifiers::has_flag(
                rules,
                world.state(),
                c6_rules::RuleFlag::DoubleNavalTraining,
                &EvalContext::for_city(city.owner, city_id),
            )
        {
            let updated = SimRuntime::rebuild(world.state());
            super::construction::grant_unit(rules, world, &updated, city_id, kind);
        }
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
