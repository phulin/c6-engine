//! City activation, growth, borders, production progress and empire resource collection.

use super::production::Credit;
use super::{
    amenity_modifiers, city_housing, city_net_amenities, housing_growth_percent, plot_yields,
    reassign_citizens,
};
use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::EntityId;
use c6_core::{CityId, PlayerId, PlotId};
use c6_rules::{Channel, CompiledRules, TargetKind};
use c6_state::{GameState, ProductionItem, WorldMut};

/// Standard Civ VI growth threshold from population `pop` to `pop + 1` (in hundredths).
/// `15 + 8*n + floor(n^1.5)` where `n = pop - 1`.
#[inline]
pub fn food_threshold_hundredths(pop: u16) -> i32 {
    food_threshold_at_speed(pop, c6_rules::GameSpeed::Standard)
}

/// The fractional power term is converted to Q8 before adjusting the total.
pub fn food_threshold_at_speed(pop: u16, speed: c6_rules::GameSpeed) -> i32 {
    let n = i32::from(pop.saturating_sub(1));
    let power = (n as f32).powf(1.5);
    let q8 = (15 + 8 * n) * 256 + (power * 256.0) as i32;
    (speed.adjust_q8(q8) >> 8) * 100
}

/// Standard culture cost for the next cultural tile (in hundredths).
pub fn border_culture_cost_hundredths(k: u16) -> i32 {
    border_culture_cost_at_speed(k, c6_rules::GameSpeed::Standard)
}

/// City::Culture drops the fractional power term before speed scaling.
pub fn border_culture_cost_at_speed(k: u16, speed: c6_rules::GameSpeed) -> i32 {
    let whole = 10 + (6.0 * f64::from(k)).powf(f64::from(1.3_f32)) as i32;
    speed.adjust(whole) * 100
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
    let completed = settle_opening(rules, world, runtime, city_id, opening);
    reassign_citizens(rules, world, city_id);
    completed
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

    // (a) Production.
    let city = world.state().cities().get(city_id)?;
    if city.used_project_charge || city.production_salvage > 0 || city.project_yields_q8 != [0; 4] {
        world.edit_city(city_id, |c| {
            c.used_project_charge = false;
            c.project_yields_q8 = [0; 4];
            c.production_overflow = c
                .production_overflow
                .saturating_add(std::mem::take(&mut c.production_salvage));
        });
    }
    discard_invalid_orders(rules, world, city_id);
    let completed_item = apply_production(
        rules,
        world,
        runtime,
        city_id,
        Credit::Turn {
            production: yields.production,
            overflow_cap: opening.overflow_cap,
        },
    );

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
        let growth = growth
            + match world
                .state()
                .congress()
                .outcome(c6_state::congress::Target::Migration(owner))
            {
                Some(true) => 20,
                Some(false) => -20,
                None => 0,
            };
        let era = world.state().start_era().opening();
        // XP2 stores the era growth rate in Q8, converted from float.
        let era_q8 = (era.growth as f32 * 0.01 * 256.0) as i64;
        let factor = ((100 + i64::from(growth)) * 256 + era_q8 * 100).max(0);
        ((after_amen * house_g as i64 * factor) / 2_560_000) as i32
    } else {
        surplus
    };
    credit_food_with_rules(rules, world, city_id, delta_food);

    // (c) Border expansion.
    let border_pct = modifiers::sum_i32(
        rules,
        world.state(),
        TargetKind::City,
        Channel::BorderGrowthPercent,
        &EvalContext::for_city(owner, city_id),
    );
    let border_culture = yields.culture.max(0) * (100 + border_pct) / 100;
    let blocked = world
        .state()
        .congress()
        .outcome(c6_state::congress::Target::Borders(owner))
        == Some(false);
    let speed = world.state().game_speed();
    let mut expand_border = false;
    world.edit_city(city_id, |c| {
        if blocked {
            return;
        }
        c.culture_stored = c.culture_stored.saturating_add(border_culture);
        let cost = border_culture_cost_at_speed(c.culture_border_count, speed);
        if c.culture_stored >= cost {
            c.culture_stored -= cost;
            expand_border = true;
        }
    });
    if expand_border {
        if let Some(plot) = pick_border_expansion_plot(rules, world.state(), city_id) {
            crate::climate::coast::claim(rules, world, city_id, plot);
            crate::world::activate_annexed_plot(rules, world, plot);
            world.edit_city(city_id, |c| {
                c.culture_border_count = c.culture_border_count.saturating_add(1);
            });
            reassign_citizens(rules, world, city_id);
        }
    }

    // (d) The engine reallocates after loyalty, even on turns with no growth.
    // (e) Combat readiness restore.
    world.edit_city(city_id, |c| {
        c.ranged_attack_used = false;
    });

    completed_item
}

/// Verified Civ VI border picker: lowest score wins among unowned plots adjacent to city territory within range 5.
pub(crate) fn pick_border_expansion_plot(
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

/// Reconcile luxury amenities for a player: each unique luxury covers the number of cities in its definition.
pub fn reconcile_luxury_amenities(rules: &CompiledRules, world: &mut WorldMut<'_>) {
    let player_ids: Vec<PlayerId> = world
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id)
        .collect();

    for pid in player_ids {
        allocate_luxuries(rules, world, pid);
    }
}

/// XP2 assigns the luxury with the highest amenity count first, ranking cities by
/// net amenities between types. Additional copies of ordinary luxuries do
/// not stack. The prior allocation is excluded from the initial ranking.
pub(crate) fn allocate_luxuries(rules: &CompiledRules, world: &mut WorldMut<'_>, pid: PlayerId) {
    let Some(player) = world.state().players().get(pid) else {
        return;
    };
    let cities = &player.cities;
    if cities.is_empty() {
        return;
    }
    let extra = modifiers::sum_i32(
        rules,
        world.state(),
        TargetKind::Player,
        Channel::OwnedLuxuryAmenities,
        &EvalContext::for_player(pid),
    );
    let available = super::luxuries::amenities(rules, world.state(), player);
    let mut resources: Vec<_> = rules
        .resources
        .iter()
        .zip(available)
        .filter_map(|(res, supply)| {
            if !supply.provides_amenities() {
                return None;
            }
            if res.class == c6_rules::ResourceClass::Bonus {
                // One allocation per domestic type, irrespective of copies.
                return Some((1, false));
            }
            let copies = match world
                .state()
                .congress()
                .outcome(c6_state::congress::Target::Luxury(res.kind))
            {
                Some(false) => return None,
                Some(true) => (supply.available() + supply.imported) as usize,
                None => 1,
            };
            let amount = i32::from(res.amenities) * copies as i32
                + if supply.available() > 0 { extra } else { 0 };
            Some((amount.max(0) as usize, copies > 1))
        })
        .collect();
    resources.sort_unstable_by_key(|&(n, _)| std::cmp::Reverse(n));
    let rank = resources
        .iter()
        .any(|&(n, repeat)| n < cities.len() || repeat);
    let mut recipients: Vec<_> = cities
        .iter()
        .filter_map(|&cid| {
            let c = world.state().cities().get(cid)?;
            let net = if rank {
                city_net_amenities(rules, world.state(), cid) - i32::from(c.luxury_amenities)
            } else {
                0
            };
            Some((cid, net, 0i16, c.luxury_amenities))
        })
        .collect();
    if recipients.is_empty() {
        return;
    }
    for (n, repeat) in resources {
        if repeat || n < recipients.len() {
            recipients.sort_by_key(|&(_, net, received, _)| net + i32::from(received));
        }
        let len = recipients.len();
        for i in 0..if repeat { n } else { n.min(len) } {
            recipients[i % len].2 += 1;
        }
    }
    for (cid, _, received, previous) in recipients {
        if received != previous {
            world.edit_city(cid, |c| c.luxury_amenities = received);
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
    apply_production(rules, world, runtime, city_id, Credit::Yield(gain))
}

fn discard_invalid_orders(rules: &CompiledRules, world: &mut WorldMut<'_>, city_id: CityId) {
    // Queued orders may become illegal after pillage, capture, obsolescence or a rival wonder.
    while let Some(order) = world
        .state()
        .cities()
        .get(city_id)
        .and_then(|c| c.active_order())
    {
        // UpdateUnitProgress checks an existing unit itself. Removing it
        // here would lose both the upgrade chain and invested production.
        if order.item.unit().is_some()
            || super::construction::check_item(
                rules,
                world.state(),
                city_id,
                order.item,
                super::construction::OrderCheck::Continuing,
            )
            .is_ok()
        {
            break;
        }
        super::queue::suspend(world, city_id, *order);
        world.edit_city(city_id, |c| {
            c.queue.remove(0);
        });
        super::queue::activate_front(rules, world, city_id);
    }
}

pub(super) fn apply_production(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    gain: Credit,
) -> Option<ProductionItem> {
    let finished = super::production::invest(rules, world, city_id, gain);
    if let Some(item) = finished {
        if let Some(kind) = item.unit() {
            trained_yields(rules, world, city_id, kind);
        }
        super::construction::finish_funded(rules, world, runtime, city_id, item);
        super::queue::activate_front(rules, world, city_id);
        if let Some(kind) = item.unit()
            && rules.unit(kind).domain == c6_rules::Domain::Sea
            && let Some(city) = world.state().cities().get(city_id)
            && modifiers::has_flag(
                rules,
                world.state(),
                c6_rules::RuleFlag::DoubleNavalTraining,
                &EvalContext::for_city(city.owner, city_id),
            )
        {
            trained_yields(rules, world, city_id, kind);
            super::construction::grant_formation(rules, world, None, city_id, kind, item.rank());
        }
    }
    finished
}

// Award once for each queue completion copy, using base unit cost.
// Gold and Faith purchases do not pass through the production queue.
fn trained_yields(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, kind: c6_core::UnitKind) {
    let def = r.unit(kind);
    if def.formation == c6_rules::FormationClass::Civilian {
        return;
    }
    let owner = w.state().cities().get(city).unwrap().owner;
    let pct = modifiers::sum_i32(
        r,
        w.state(),
        TargetKind::City,
        Channel::TrainedSciencePercent,
        &EvalContext::for_city(owner, city),
    );
    if pct > 0 {
        let cost = w.state().game_speed().adjust(def.cost);
        crate::progression::credit_science(r, w, owner, cost * pct);
    }
}

pub fn credit_food(world: &mut WorldMut<'_>, city_id: CityId, delta_food: i32) -> bool {
    credit_food_with_rules(c6_rules::stock_rules().0, world, city_id, delta_food)
}

pub(super) fn credit_food_with_rules(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
    delta_food: i32,
) -> bool {
    let speed = world.state().game_speed();
    let mut pop_changed = false;
    crate::progression::religion::benefits::change(rules, world, city_id, |c| {
        c.food_stored = c.food_stored.saturating_add(delta_food);
        let thresh = food_threshold_at_speed(c.population, speed);
        if c.food_stored >= thresh {
            c.food_stored -= thresh;
            c.population = c.population.saturating_add(1);
            let next_thresh = food_threshold_at_speed(c.population, speed);
            c.food_stored = c.food_stored.min(next_thresh - 1);
            pop_changed = true;
        } else if c.food_stored < 0 {
            if c.population > 1 {
                c.population -= 1;
                let prev_thresh = food_threshold_at_speed(c.population, speed);
                c.food_stored = (prev_thresh + c.food_stored).max(0);
                pop_changed = true;
            } else {
                c.food_stored = 0;
            }
        }
    });

    pop_changed
}

/// City::Gold::GetPlotPurchaseCost, in hundredths of gold.
/// Adjacency is to any territory of the owner, including another city.
pub fn plot_purchase_cost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
) -> Option<i64> {
    // Only the full civilization level can annex plots using gold.
    if state.players().get(actor)?.kind != c6_state::PlayerKind::Major {
        return None;
    }
    let c = state.cities().get(city)?;
    let board = state.board();
    if actor != c.owner || plot.index() >= board.plot_count() || board.owner(plot).is_some() {
        return None;
    }
    let distance = board.geometry().distance(c.plot, plot);
    if distance > 3
        || !board
            .geometry()
            .neighborhood(plot, 1)
            .any(|p| board.owner(p) == Some(actor))
    {
        return None;
    }
    let base = 25 * i64::from(distance);
    let mut cost = base + 4 * base * super::actions::progress_percent(rules, state, actor) / 100;
    cost = i64::from(state.game_speed().adjust(cost as i32));
    // Purchase divisor is applied before the card, never after it.
    cost -= cost % 5;
    let pct = modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::PlotCostPercent,
        &EvalContext::for_city(actor, city),
    );
    cost = cost * (100 + i64::from(pct)) / 100;
    (cost > 0).then_some(cost * 100)
}
