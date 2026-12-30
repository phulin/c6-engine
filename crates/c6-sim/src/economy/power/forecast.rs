//! Owner-only power forecasts for a single activation.
use super::{Delivery, dispatch, military_upkeep};
use crate::{
    GameEvent,
    diplomacy::loyalty,
    economy::{self, stockpile, treasury},
    engine, progression,
    runtime::SimRuntime,
};
use c6_core::{BitMask64, CityId, PlayerId, PlotId, ResourceKind, Yields};
use c6_rules::{CompiledRules, GreatPersonClass, StockIds};
use c6_state::{
    Delta, DeltaLog, GameState, PlayerKind, ProductionItem, ProductionOrder, disasters::Reactor,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CityPower {
    pub city: CityId,
    pub amenities: i32,
    pub luxury_amenities: i16,
    pub park_amenities: u16,
    pub required: u16,
    /// Demand in the power panel's order. A final None combines modifiers.
    /// This order does not give any consumer priority during a shortage.
    pub requirements: Vec<(Option<c6_core::BuildingKind>, u16)>,
    pub free: u16,
    pub temporary: u16,
    pub by_project: bool,
    pub missing: u16,
    pub last_power_notice: u32,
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
        let mut requirements: Vec<_> = c
            .power_consumers(r)
            .map(|b| (Some(b.kind), b.power_demand))
            .collect();
        requirements.sort_unstable_by_key(|(k, _)| r.building(k.unwrap()).power_order);
        if c.modifier_power() > 0 {
            requirements.push((None, c.modifier_power()));
        }
        let required = requirements
            .iter()
            .fold(0u16, |n, (_, amount)| n.saturating_add(*amount));
        let temporary = c.temporary_power();
        Self {
            city: c.id,
            required,
            requirements,
            free,
            temporary,
            by_project,
            last_power_notice: c.last_power_notice,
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
            luxury_amenities: c.luxury_amenities,
            park_amenities: c.park_amenities,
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
    /// Majority at the production check, after founder-turn spread.
    pub religion_before_production: Option<c6_core::ReligionId>,
    /// Majority after growth and any resulting follower redistribution.
    pub religion: Option<c6_core::ReligionId>,
    pub loyalty_q8: i32,
    /// Pending transfer after this city's turn. Dispatch excludes lost cities.
    pub rebelled: bool,
    pub annexed: Option<PlotId>,
    pub before_production: CityPower,
    /// Q8 production before overflow and order-specific bonuses.
    pub production_q8: i64,
    pub completed: Option<ProductionItem>,
    pub previous_production: Option<c6_state::PreviousProduction>,
    /// Remaining front, including fractional investment after this turn.
    pub front: Option<ProductionOrder>,
    /// Growth credit after production, before threshold and starvation handling.
    pub food_change_q8: i64,
    pub population: u16,
    pub housing: i32,
    pub food_stored: i32,
    pub food_fraction: u8,
    /// Owner warning history after growth and before any transfer.
    pub growth_notices: c6_state::entities::GrowthNotices,
    /// Jobs at the end of this city's activation, including repeated specialists.
    pub worked_plots: Vec<PlotId>,
}

/// Owner results through faith, before collection or any city production.
/// Balances retain 1/6400 units. The tax bill is in display hundredths.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct OpeningSettlement {
    /// Raw contribution of the preceding Great Person earnings at payment.
    pub unused_faith_q8: i64,
    /// Local contributions to the lifetime tourism ledger during DoCulture.
    /// Separate additions on one plot round independently. Does not include
    /// international influence or the subsequent era change.
    pub tourism_credits: Vec<(PlotId, i32)>,
    /// New dominance affects closing route yields, after opening tax.
    pub international_tourism: Vec<progression::culture::TourismProjection>,
    pub tax: treasury::GoldBudget,
    pub gold_precise: i64,
    pub faith_precise: i64,
    pub bankruptcy_amenities: u16,
    pub disbanded: Vec<c6_state::UnitInstance>,
    pub technologies: Vec<c6_core::TechKind>,
    pub civics: Vec<c6_core::CivicKind>,
    pub active_policies: Vec<c6_core::PolicyKind>,
}

/// Great Person balances retain 1/6400 units, including project awards.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct PersonAccount {
    /// Accumulated points, excluding free recruitment credit.
    pub balance_precise: i64,
    /// This activation's earnings, independent of the accumulated balance.
    pub earned_precise: i64,
    /// Only an existing public offer below the recruitment threshold can
    /// be priced without predicting who wins a claim.
    pub patronage: Option<Patronage>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Patronage {
    pub person: c6_rules::great_people::IndividualId,
    /// Whole currency, as in the live Great People panel.
    pub gold: i32,
    pub faith: i32,
    pub affordable_gold: bool,
    pub affordable_faith: bool,
}

fn person_accounts(
    r: &CompiledRules,
    state: &GameState,
    p: &c6_state::Player,
) -> [PersonAccount; GreatPersonClass::COUNT] {
    use c6_state::income::CENT;
    let mut accounts = GreatPersonClass::ALL.map(|class| {
        let i = class as usize;
        PersonAccount {
            balance_precise: i64::from(p.gp_points[i]) * CENT
                + i64::from(p.gp_fractions.balance[i]),
            earned_precise: i64::from(p.gp_earned[i]) * CENT + i64::from(p.gp_fractions.earned[i]),
            patronage: None,
        }
    });
    for choice in progression::great_people::choices(r, state, p.id) {
        if !choice.can_recruit
            && let (Some(gold), Some(faith)) = (choice.gold_cost, choice.faith_cost)
            && let Some(def) = choice.person.definition()
        {
            accounts[def.class as usize].patronage = Some(Patronage {
                person: choice.person,
                gold,
                faith,
                affordable_gold: p.gold >= i64::from(gold) * 100,
                affordable_faith: p.faith >= i64::from(faith) * 100,
            });
        }
    }
    accounts
}

/// One activation at today's turn date. Stock is capped before
/// collection and unit maintenance precedes production. All city queues,
/// population and assignments advance in order. An explicit power order
/// is assumed funded on its production step. Other orders earn normal credit.
/// Owner payments and imports expire after tax on their due date.
/// Includes visible spy returns, observed founder spread, governor establishment, loyalty and
/// deferred rebellions alongside visible cached cultural claims. Excludes
/// intervening turns, foreign activations, random era boosts, wonder
/// annexations and aging. Private inputs, replacement border draws, new
/// resource types and random rewards make the forecast unavailable.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct PowerForecast {
    /// Owner accounts at dispatch, before any claims or replacement draws.
    /// Indexed by GreatPersonClass, including exhausted classes.
    pub great_people: [PersonAccount; GreatPersonClass::COUNT],
    /// Raw Faith contribution from these earnings at the closing rate.
    pub closing_unused_faith_q8: i64,
    pub opening: OpeningSettlement,
    /// Light-years credited before city production, with the selected queue active.
    pub opening_expedition_speed: u16,
    /// Live light-years per turn after production, transfers and fuel dispatch.
    pub expedition_speed: u16,
    /// Gross rates sampled separately at science, tax, culture and faith.
    pub opening_income_q8: economy::IncomeQ8,
    /// Opening gold after maintenance and siphoning in 1/6400 units.
    pub opening_net_gold_precise: i64,
    pub activation: Vec<CityActivation>,
    /// Rates for retained cities after dispatch, in activation order.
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
    /// Gross recurring rates after dispatch, including the refreshed
    /// unused Great Person points, in the same units as opening_income_q8.
    pub closing_income_q8: economy::IncomeQ8,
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
    project(r, ids, state, runtime, actor, order).map(|(result, _)| result)
}

/// Eligibility and prices at dispatch, before trader movement and unit orders.
/// The prices are in hundredths, independent of whether the owner can afford them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderForecast {
    pub producible: bool,
    pub gold: Option<i64>,
    pub faith: Option<i64>,
    pub affordable_gold: bool,
    pub affordable_faith: bool,
    /// Recruitment after this activation's pressure and production changes.
    pub religious_purchase: Option<economy::ReligiousPurchase>,
}

pub fn forecast_order(
    r: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    city: CityId,
    item: ProductionItem,
) -> Option<OrderForecast> {
    use ProductionItem::*;
    if state.cities().get(city)?.owner != actor {
        return None;
    }
    match item {
        District { plot, .. } | Wonder { plot, .. } => {
            if plot.index() >= state.board().plot_count()
                || !state.players().get(actor)?.visible.contains(plot.index())
                || state.board().city_owner(plot) != Some(city)
            {
                return None;
            }
        }
        RepairDistrict(d) if state.districts().get(d)?.city != city => return None,
        Formation { kind, .. } | Unit(kind) if kind.index() >= r.units.len() => return None,
        _ => {}
    }
    let (_, s) = project(r, ids, state, runtime, actor, None)?;
    if s.cities().get(city)?.owner != actor {
        return None;
    }
    let p = s.players().get(actor)?;
    let producible = economy::can_produce(r, &s, city, item).is_ok();
    let gold = producible
        .then(|| economy::gold_purchase_cost_hundredths(r, &s, city, item))
        .flatten();
    let mut religious_purchase = None;
    let faith = match item {
        Unit(kind) if r.unit(kind).religious_strength > 0 => {
            religious_purchase = economy::religious_purchase(r, &s, actor, city, kind);
            religious_purchase.map(|q| q.faith_hundredths)
        }
        Building(k) => progression::religion::benefits::building_cost(r, &s, actor, city, k).ok(),
        Unit(_) | Formation { .. } => economy::faith_order_cost(r, &s, city, item).ok(),
        District { kind, plot } => economy::faith_district_cost(r, &s, actor, city, kind, plot),
        _ => None,
    };
    Some(OrderForecast {
        religious_purchase,
        producible,
        gold,
        faith,
        affordable_gold: gold.is_some_and(|price| p.gold >= price),
        affordable_faith: faith.is_some_and(|price| p.faith >= price),
    })
}

fn project(
    r: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    order: Option<(CityId, ProductionItem)>,
) -> Option<(PowerForecast, GameState)> {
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
                if matches!(
                    r.project(k).space,
                    Some(
                        c6_rules::SpaceProject::Expedition
                            | c6_rules::SpaceProject::LagrangeLaser(_)
                            | c6_rules::SpaceProject::TerrestrialLaser
                    )
                ) || r.project(k).plant.is_some()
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
        unused_faith_q8: statement.unused_faith_q8,
        tourism_credits: statement.tourism.locations,
        international_tourism: statement.tourism.international,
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
    progression::religion::project_pressure(r, &mut w, actor)?;
    progression::great_people::accrue(
        r,
        &mut w,
        actor,
        progression::great_people::Settlement::Forecast,
    );
    crate::diplomacy::weariness::settle(&mut w, actor);
    // Espionage runs after treasury and before city production. A lost post
    // diverts even a future arrival immediately. Never check the actual
    // owner of a destination outside the player's current sight.
    let owner = state.players().get(actor)?;
    for &index in owner.off_map_spies() {
        let agent = owner.espionage.spies[usize::from(index)]?;
        if agent.escape.is_none()
            && let Some(plot) = agent.return_plot
            && !owner.visible.contains(plot.index())
        {
            return None;
        }
    }
    crate::espionage::return_spies(r, &mut w, actor, &mut Vec::new());
    crate::climate::reset_consumption(&mut w, actor);
    let extracted = stockpile::collect(r, &mut w, actor);
    progression::parks::settle(&mut w, actor);
    military_upkeep(r, &mut w, actor);
    crate::diplomacy::influence::advance(r, &mut w, actor);
    // Player Stats samples the existing stations before cities build any
    // new ones. Logistics can power a station until its own completion.
    let opening_expedition_speed = progression::space::speed(r, w.state(), actor);
    progression::activate_era(r, &mut w, actor);
    let favor = w.state().players().get(actor)?.diplomatic_favor;
    let mut activation = Vec::with_capacity(roster.len());
    let mut spatial = std::borrow::Cow::Borrowed(runtime);
    let mut checked = 0;
    let mut rebellions = Vec::new();
    // Tax can vacate a training site before even the first city acts.
    for (city, _) in roster {
        if check_projection(r, state, &w, actor, &mut checked)? {
            spatial.to_mut().sync_spatial(r, &projected, &mut log);
            w = projected.world_mut(&mut log);
        }
        let s = w.state();
        let c = s.cities().get(city)?;
        let religion_before_production = c.majority_religion();
        let border_count = c.culture_border_count;
        let preview = c.next_culture_plot;
        let output = economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city);
        let before_production =
            CityPower::read(r, s, c, super::free_power(r, s, c).max(0) as u16, output);
        let funded = order.filter(|(id, _)| *id == city).map(|(_, item)| item);
        let turn = economy::production::CityTurn::Forecast { funded };
        let step = economy::settlement::through_borders(r, &mut w, &spatial, city, output, turn)?;
        if funded.is_some() && step.completed != funded {
            return None;
        }
        // Include a newly trained garrison even for the last city.
        if check_projection(r, state, &w, actor, &mut checked)? {
            spatial.to_mut().sync_spatial(r, &projected, &mut log);
            w = projected.world_mut(&mut log);
        }
        if !loyalty::can_project(r, state, w.state(), city, &spatial, step.output) {
            return None;
        }
        let transfer = economy::finish_city(r, &mut w, &spatial, city, step.output);
        if let Some(target) = transfer {
            rebellions.push((city, target));
        }
        let s = w.state();
        let c = s.cities().get(city)?;
        activation.push(CityActivation {
            religion_before_production,
            religion: c.majority_religion(),
            loyalty_q8: c.loyalty_q8(),
            rebelled: transfer.is_some(),
            annexed: preview.filter(|_| c.culture_border_count > border_count),
            before_production,
            production_q8: output.production_q8,
            completed: step.completed,
            previous_production: c.previous_production,
            front: c.active_order().copied(),
            food_change_q8: step.food_change_q8,
            population: c.population,
            housing: economy::city_housing(r, s, city),
            food_stored: c.food_stored,
            food_fraction: c.food_fraction,
            growth_notices: c.growth_notices,
            worked_plots: c.worked_plots.clone(),
        });
    }
    for (city, target) in rebellions {
        // New defenders and displaced units can depend on hidden plots.
        let c = state.cities().get(city)?;
        let p = state.players().get(actor)?;
        if !state
            .board()
            .geometry()
            .neighborhood(c.plot, 3)
            .all(|plot| p.visible.contains(plot.index()))
        {
            return None;
        }
        crate::lifecycle::ownership::rebel(r, &mut w, city, target)?;
    }
    if w.state().players().get(actor)?.cities.len() != activation.len() {
        economy::settlement::refresh_supply(r, &mut w, actor);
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
    Some((
        PowerForecast {
            great_people: person_accounts(r, s, p),
            closing_unused_faith_q8: budget.unused_faith_q8,
            opening,
            opening_expedition_speed,
            expedition_speed: progression::space::speed(r, s, actor),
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
            closing_income_q8: budget.total,
        },
        projected,
    ))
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
        match *delta {
            Delta::GameplayRngAccessed | Delta::MapRngAccessed | Delta::PolicyRngAccessed => {
                return None;
            }
            Delta::DiplomacyChanged { a, b } if a == actor || b == actor => {
                let minor = if a == actor { b } else { a };
                // The first rebellion can create a Free Cities seat during
                // projection. Only city-states need a pre-turn survey.
                if w.state().players().get(minor)?.kind == PlayerKind::CityState {
                    let host = before.players().get(minor)?;
                    let owner = before.players().get(actor)?;
                    // The met city-state panel discloses totals and imports.
                    // A new patron also receives the minor's private survey
                    // and contacts. Never ask what is in that survey.
                    if !before.diplomacy().has_met(actor, minor)
                        || !owner
                            .visible
                            .contains(before.cities().get(host.capital)?.plot.index())
                        || (before.suzerain(minor) != w.state().suzerain(minor)
                            && owner.visible.iter_ones().count() != before.board().plot_count())
                    {
                        return None;
                    }
                }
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
