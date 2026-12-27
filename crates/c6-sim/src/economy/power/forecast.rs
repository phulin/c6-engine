//! Owner-only power forecasts for a single activation.
use super::{Delivery, dispatch, military_upkeep};
use crate::{
    GameEvent,
    economy::{self, stockpile, treasury},
    engine, progression,
    runtime::SimRuntime,
};
use c6_core::{BitMask64, CityId, PlayerId, PlotId, ResourceKind, Yields};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    Delta, DeltaLog, GameState, PlayerKind, ProductionItem, ProductionOrder, disasters::Reactor,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CityPower {
    pub city: CityId,
    pub amenities: i32,
    pub required: u16,
    pub free: u16,
    pub temporary: u16,
    pub by_project: bool,
    pub missing: u16,
    pub reactor: Option<Reactor>,
    /// Gross recurring yields in hundredths after all regional effects.
    pub yields: Yields,
}

impl CityPower {
    fn read(
        r: &CompiledRules,
        s: &GameState,
        c: &c6_state::City,
        free: u16,
        output: economy::OpeningYields,
    ) -> Self {
        let by_project = c.powered_by_project(r);
        let required = c.required_power(r);
        let temporary = c.temporary_power();
        Self {
            city: c.id,
            required,
            free,
            temporary,
            by_project,
            missing: if by_project {
                0
            } else {
                required.saturating_sub(temporary).saturating_sub(free)
            },
            reactor: s
                .climate()
                .disasters
                .reactors
                .iter()
                .find(|site| site.city == c.id)
                .copied(),
            amenities: output.amenities,
            yields: output.yields,
        }
    }

    /// Live renewable sources and project status alongside the temporary
    /// deliveries from the previous dispatch.
    pub fn current(r: &CompiledRules, s: &GameState, city: CityId) -> Option<Self> {
        let c = s.cities().get(city)?;
        if s.players().get(c.owner)?.kind != PlayerKind::Major {
            return None;
        }
        let free = super::free_power(r, s, c).max(0) as u16;
        Some(Self::read(
            r,
            s,
            c,
            free,
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city),
        ))
    }
}

/// The city's production step uses last dispatch's temporary power, live
/// renewables, and the results of any earlier city's projected completion.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CityActivation {
    pub before_production: CityPower,
    /// Q8 production before overflow and order-specific bonuses.
    pub production_q8: i64,
    pub completed: Option<ProductionItem>,
    /// Remaining front, including fractional investment after this turn.
    pub front: Option<ProductionOrder>,
    /// Growth credit after production, before threshold and starvation handling.
    pub food_change_q8: i64,
    pub population: u16,
    pub housing: i32,
    pub food_stored: i32,
    pub food_fraction: u8,
    /// Jobs at the end of this city's activation, including repeated specialists.
    pub worked_plots: Vec<PlotId>,
}

/// Owner results through faith, before collection or any city production.
/// Balances retain 1/6400 units. The tax bill is in display hundredths.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct OpeningSettlement {
    pub tax: treasury::GoldBudget,
    pub gold_precise: i64,
    pub faith_precise: i64,
    pub bankruptcy_amenities: u16,
    pub disbanded: Vec<c6_state::UnitInstance>,
    pub technologies: Vec<c6_core::TechKind>,
    pub civics: Vec<c6_core::CivicKind>,
    pub active_policies: Vec<c6_core::PolicyKind>,
}

/// One activation at today's turn date. Stock is capped before
/// collection and unit maintenance precedes production. All city queues,
/// population and assignments advance in order. An explicit power order
/// is assumed funded on its production step. Other orders earn normal credit.
/// Owner payments and imports expire after tax on their due date.
/// Holds borders, loyalty and other diplomacy fixed. No intervening turns,
/// passive conversions, random era boosts, transfers or aging. Random
/// rewards and newly revealed resource types make the forecast unavailable.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct PowerForecast {
    pub opening: OpeningSettlement,
    /// Gross rates sampled separately at science, tax, culture and faith.
    pub opening_income_q8: economy::IncomeQ8,
    /// Opening gold after maintenance and siphoning in 1/6400 units.
    pub opening_net_gold_precise: i64,
    pub activation: Vec<CityActivation>,
    /// Rates after dispatch, in the same order as activation.
    pub cities: Vec<CityPower>,
    pub deliveries: Vec<Delivery>,
    pub fuel: Vec<(ResourceKind, i32)>,
    pub stock: Vec<i32>,
    pub military_shortages: BitMask64,
    pub unit_emissions: i32,
    pub power_emissions: i32,
    /// Cumulative owner footprint after this dispatch and any recapture.
    /// Uses the same fractional fuel accounts as the round boundary.
    pub owner_co2: i32,
    /// Direct completion awards only. Relative CO2 scoring waits for
    /// all other players' actions at the next world turn.
    pub project_favor: i32,
    pub project_accords_points: i32,
    /// Post-dispatch empire rates in hundredths. Gold includes maintenance and siphoning.
    pub net_yields: Yields,
    pub gold_budget: treasury::GoldBudget,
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
                    && b.regional.is_none()
                    && b.plant.is_none()
                    && !b
                        .modifiers
                        .iter()
                        .any(|m| m.channel == c6_rules::Channel::CityPower)
                {
                    return None;
                }
            }
            ProductionItem::Project(k)
                if r.project(k).plant.is_some()
                    || r.project(k).recapture.is_some()
                    || r.project(k)
                        .activity
                        .as_ref()
                        .is_some_and(|a| a.fully_powered) => {}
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
    let mut roster = Vec::with_capacity(state.players().get(actor)?.cities.len());
    let mut events = vec![];
    let statement = engine::opening_income(
        r,
        ids,
        &mut w,
        actor,
        &mut roster,
        &mut events,
        engine::IncomeScope::OwnerForecast,
    );
    let p = w.state().players().get(actor)?;
    let mut opening = OpeningSettlement {
        tax: statement.tax,
        gold_precise: p.gold_precise(),
        faith_precise: p.faith_precise(),
        bankruptcy_amenities: p.bankruptcy_amenities,
        active_policies: p.active_policies.clone(),
        technologies: vec![],
        civics: vec![],
        disbanded: vec![],
    };
    for event in events {
        match event {
            GameEvent::TechCompleted { player, tech } if player == actor => {
                opening.technologies.push(tech)
            }
            GameEvent::CivicCompleted { player, civic } if player == actor => {
                opening.civics.push(civic)
            }
            GameEvent::UnitDisbanded { player, unit } if player == actor => {
                opening.disbanded.push(c6_state::UnitInstance::Unit(unit))
            }
            GameEvent::SpyDisbanded { player, spy } if player == actor => {
                opening.disbanded.push(c6_state::UnitInstance::Spy(spy))
            }
            _ => {}
        }
    }
    crate::diplomacy::weariness::settle(&mut w, actor);
    crate::climate::reset_consumption(&mut w, actor);
    let extracted = stockpile::collect(r, &mut w, actor);
    economy::allocate_luxuries(r, &mut w, actor);
    military_upkeep(r, &mut w, actor);
    // Local promotions become effective after collection, before construction
    // and regional dispatch. Do not advance foreign turns or diplomacy.
    w.advance_governors(actor);
    progression::activate_era(r, &mut w, actor);
    let favor = w.state().players().get(actor)?.diplomatic_favor;
    let mut activation = Vec::with_capacity(roster.len());
    let mut spatial = std::borrow::Cow::Borrowed(runtime);
    let mut checked = 0;
    // Tax can vacate a training site before even the first city acts.
    for (city, _) in roster {
        if check_projection(r, state, &w, actor, &mut checked)? {
            spatial.to_mut().sync_spatial(&projected, &mut log);
            w = projected.world_mut(&mut log);
        }
        let s = w.state();
        let c = s.cities().get(city)?;
        let output = economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city);
        let before_production =
            CityPower::read(r, s, c, super::free_power(r, s, c).max(0) as u16, output);
        let funded = order.filter(|(id, _)| *id == city).map(|(_, item)| item);
        let turn = economy::production::CityTurn::Forecast { funded };
        let step =
            economy::settlement::production_and_growth(r, &mut w, &spatial, city, output, turn)?;
        if funded.is_some() && step.completed != funded {
            return None;
        }
        economy::reassign_citizens(r, &mut w, city);
        let s = w.state();
        let c = s.cities().get(city)?;
        activation.push(CityActivation {
            before_production,
            production_q8: output.production_q8,
            completed: step.completed,
            front: c.active_order().copied(),
            food_change_q8: step.food_change_q8,
            population: c.population,
            housing: economy::city_housing(r, s, city),
            food_stored: c.food_stored,
            food_fraction: c.food_fraction,
            worked_plots: c.worked_plots.clone(),
        });
    }
    let deliveries = dispatch(r, &mut w, actor, Some(extracted));
    check_projection(r, state, &w, actor, &mut checked)?;
    let s = w.state();
    let p = s.players().get(actor)?;
    let mut cities = Vec::with_capacity(p.cities.len());
    let budget = treasury::budget(r, ids, s, actor, |city, opening| {
        let c = s.cities().get(city).unwrap();
        cities.push(CityPower::read(r, s, c, c.free_power_at_dispatch, opening));
    });
    let mut net_yields = budget.total.research();
    net_yields.gold = budget.gold.net() as i32;
    net_yields.faith = (budget.total.faith * 100 / 256) as i32;
    for c in &cities {
        net_yields.production += c.yields.production;
        net_yields.food += c.yields.food;
    }
    let accords_score = |g: &GameState| {
        g.congress()
            .competition(c6_rules::CompetitionKind::ClimateAccords)
            .and_then(|c| c.score(actor))
            .unwrap_or(0)
    };
    Some(PowerForecast {
        opening,
        opening_income_q8: statement.gross,
        opening_net_gold_precise: statement.net_precise,
        gold_budget: budget.gold,
        activation,
        owner_co2: s
            .climate()
            .account(actor)
            .map_or(0, |a| a.co2(r, s.game_speed(), false)),
        project_favor: p.diplomatic_favor - favor,
        project_accords_points: accords_score(s) - accords_score(state),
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

/// Reject a new *type* even when no deposit exists. Testing the actual
/// map here would itself signal a hidden deposit through forecast availability.
fn check_projection(
    rules: &CompiledRules,
    before: &GameState,
    w: &c6_state::WorldMut<'_>,
    actor: PlayerId,
    checked: &mut usize,
) -> Option<bool> {
    let changes = w.pending_changes().entries();
    let mut moved = false;
    for delta in &changes[*checked..] {
        match delta {
            Delta::GameplayRngAccessed | Delta::MapRngAccessed | Delta::PolicyRngAccessed => {
                return None;
            }
            Delta::UnitSpawned { .. }
            | Delta::UnitRemoved { .. }
            | Delta::UnitMoved { .. }
            | Delta::FullRebuild => moved = true,
            _ => {}
        }
    }
    *checked = changes.len();
    let prior = before.players().get(actor)?.resource_knowledge();
    let now = w.state().players().get(actor)?.resource_knowledge();
    if rules
        .resources
        .iter()
        .any(|d| !prior.sees_resource(d) && now.sees_resource(d))
    {
        return None;
    }
    Some(moved)
}
