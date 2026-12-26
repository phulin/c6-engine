//! Clean, event-driven Gathering Storm Eureka (40% Tech) and Inspiration (40% Civic) triggers.

use crate::progression::{boost_civic, boost_tech};
use c6_core::PlayerId;
use c6_rules::{CompiledRules, StockIds};
use c6_state::{ProductionItem, WorldMut};

pub fn on_city_founded(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: c6_core::PlotId,
) {
    if world.state().board().is_coastal_land(plot) {
        boost_tech(rules, world, actor, ids.sailing);
    }
}

pub fn on_camp_cleared(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    boost_civic(rules, world, actor, ids.c_military_tradition);
}

pub fn on_barbarian_killed(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    let killed = if let Some(mut p) = world.player_mut(actor) {
        p.barbarians_killed = p.barbarians_killed.saturating_add(1);
        p.barbarians_killed
    } else {
        0
    };
    if killed >= 3 {
        boost_tech(rules, world, actor, ids.bronze_working);
    }
}

pub fn on_improvement_built(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    imp: c6_core::ImprovementKind,
) {
    let count = if let Some(mut p) = world.player_mut(actor) {
        p.improvements_built = p.improvements_built.saturating_add(1);
        p.improvements_built
    } else {
        0
    };
    if count >= 3 {
        boost_civic(rules, world, actor, ids.c_craftsmanship);
    }
    if imp == ids.farm {
        boost_tech(rules, world, actor, ids.irrigation);
    } else if imp == ids.mine {
        boost_tech(rules, world, actor, ids.wheel);
    } else if imp == ids.quarry {
        boost_tech(rules, world, actor, ids.masonry);
    } else if imp == ids.pasture {
        boost_tech(rules, world, actor, ids.horseback_riding);
    }
}

pub fn on_production_completed(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    item: ProductionItem,
) {
    match item {
        ProductionItem::District { .. } => {
            boost_civic(rules, world, actor, ids.c_state_workforce);
        }
        ProductionItem::Building(b) if b == ids.ancient_walls => {
            boost_tech(rules, world, actor, ids.engineering);
        }
        ProductionItem::Unit(u) if u == ids.galley => {
            boost_tech(rules, world, actor, ids.shipbuilding);
        }
        _ => {}
    }
}

pub fn on_major_met(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    boost_tech(rules, world, actor, ids.writing);
}

pub fn on_city_grew(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    _new_pop: u16,
) {
    empire_population(rules, world, actor, ids.c_early_empire);
}

pub(crate) fn empire_population(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    inspiration: c6_core::CivicKind,
) {
    let state = world.state();
    let Some(p) = state.players().get(actor) else {
        return;
    };
    if !p.has_civic(inspiration)
        && !p.civic_boosts.contains(inspiration.index())
        && p.cities
            .iter()
            .filter_map(|&city| state.cities().get(city))
            .map(|c| u32::from(c.population))
            .sum::<u32>()
            >= 6
    {
        boost_civic(rules, world, actor, inspiration);
    }
}

pub(crate) fn on_route_started(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    let count = crate::economy::trade::active_route_count(world.state(), actor);
    if count >= 1 {
        boost_tech(rules, world, actor, ids.currency);
    }
    if count >= 4 {
        boost_civic(rules, world, actor, ids.c_medieval_faires);
    }
}
