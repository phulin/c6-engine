//! Owner-only power forecasts for a single activation.
use super::{Delivery, dispatch, military_upkeep};
use crate::{
    economy::{self, stockpile, treasury},
    runtime::SimRuntime,
};
use c6_core::{BitMask64, CityId, PlayerId, ResourceKind, Yields};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    DeltaLog, GameState, PlayerKind, ProductionItem, ProductionOrder, disasters::Reactor,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CityPower {
    pub city: CityId,
    pub required: u16,
    pub free: u16,
    pub temporary: u16,
    pub by_project: bool,
    pub missing: u16,
    pub reactor: Option<Reactor>,
    /// Gross recurring yields in hundredths after all regional effects.
    pub yields: Yields,
}

/// One activation at today's extraction rates. Stock is capped before
/// collection, unit maintenance precedes production and the next queue
/// entry takes effect before dispatch. Workers and population are held
/// fixed. No other construction, transfers, intervening turns, events or
/// aging are projected. Compare with the no-order case for marginal changes.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct PowerForecast {
    pub cities: Vec<CityPower>,
    pub deliveries: Vec<Delivery>,
    pub fuel: Vec<(ResourceKind, i32)>,
    pub stock: Vec<i32>,
    pub military_shortages: BitMask64,
    pub unit_emissions: i32,
    pub power_emissions: i32,
    /// Empire rates in hundredths. Gold includes maintenance and siphoning.
    pub net_yields: Yields,
}

pub fn forecast(
    r: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    order: Option<(CityId, ProductionItem)>,
) -> Option<PowerForecast> {
    if state.players().get(actor)?.kind != PlayerKind::Major {
        return None;
    }
    if let Some((city, item)) = order {
        if state.cities().get(city)?.owner != actor {
            return None;
        }
        economy::can_produce(r, state, city, item).ok()?;
        match item {
            ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) => {
                let b = r.building(k);
                if b.power_demand == 0
                    && b.plant.is_none()
                    && !b
                        .modifiers
                        .iter()
                        .any(|m| m.channel == c6_rules::Channel::CityPower)
                {
                    return None;
                }
            }
            ProductionItem::Project(k) if r.project(k).plant.is_some() => {}
            _ => return None,
        }
    }
    // The city yield and treasury evaluators read modifiers, amenities,
    // production categories and regional overlap from the same snapshot.
    // Keep all hypothetical writes (including RNG and deltas) private.
    let mut projected = state.clone();
    let mut log = DeltaLog::new();
    let mut w = projected.world_mut(&mut log);
    if let Some((city, item)) = order {
        let cost =
            economy::city_production_cost_hundredths(r, state, state.cities().get(city)?, item);
        economy::queue::place_order(
            r,
            &mut w,
            city,
            ProductionOrder {
                item,
                cost,
                progress: 0,
                fraction: 0,
            },
            false,
        );
    }
    stockpile::trim(r, &mut w, actor);
    let extracted = stockpile::collect(r, &mut w, actor);
    economy::allocate_luxuries(r, &mut w, actor);
    military_upkeep(r, &mut w, actor);
    if let Some((city, item)) = order {
        if w.state().cities().get(city)?.active_order()?.item != item {
            return None;
        }
        w.edit_city(city, |c| {
            c.queue.remove(0);
            c.project_yields_q8 = [0; 4];
        });
        economy::construction::finish_funded(r, &mut w, runtime, city, item);
        economy::queue::activate_front(r, &mut w, city);
    }
    let deliveries = dispatch(r, &mut w, actor, Some(extracted));
    let s = w.state();
    let p = s.players().get(actor)?;
    let mut cities = Vec::with_capacity(p.cities.len());
    let budget = treasury::budget(r, ids, s, actor, |city, opening| {
        let c = s.cities().get(city).unwrap();
        let by_project = c.powered_by_project(r);
        let required = c.required_power(r);
        cities.push(CityPower {
            city,
            required,
            free: c.free_power_at_dispatch,
            temporary: c.temporary_power(),
            by_project,
            missing: if by_project {
                0
            } else {
                required.saturating_sub(c.power_supplied)
            },
            reactor: s
                .climate()
                .disasters
                .reactors
                .iter()
                .find(|site| site.city == city)
                .copied(),
            yields: opening.yields,
        });
    });
    let mut net_yields = budget.total.research();
    net_yields.gold = budget.gold.net() as i32;
    net_yields.faith = (budget.total.faith * 100 / 256) as i32;
    for c in &cities {
        net_yields.production += c.yields.production;
        net_yields.food += c.yields.food;
    }
    Some(PowerForecast {
        cities,
        deliveries,
        fuel: p.power_fuel.clone(),
        stock: p.strategic_stock.clone(),
        military_shortages: p.shortages,
        unit_emissions: s.climate().unit_emissions - state.climate().unit_emissions,
        power_emissions: s.climate().power_emissions - state.climate().power_emissions,
        net_yields,
    })
}
