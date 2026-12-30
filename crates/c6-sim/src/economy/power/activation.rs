//! Economic activation and owner-visible projections of the same city sequence.
use super::{Delivery, dispatch};
use crate::Activation;
use crate::state::{GameState, PlayerKind, ProductionItem, ProductionOrder, disasters::Reactor};
use crate::{
    diplomacy::loyalty,
    economy::{self, stockpile, treasury},
    engine, progression,
};
use c6_core::Q8;
use c6_core::{BitMask64, CityId, PlayerId, PlotId, ResourceKind, Yields};
use c6_rules::{CompiledRules, GreatPersonClass};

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
        c: &crate::state::City,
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
    pub previous_production: Option<crate::state::PreviousProduction>,
    /// Remaining front, including fractional investment after this turn.
    pub front: Option<ProductionOrder>,
    /// Growth credit after production, before threshold and starvation handling.
    pub food_change_q8: i64,
    pub population: u16,
    pub housing: i32,
    pub food_stored: i32,
    pub food_fraction: u8,
    /// Owner warning history after growth and before any transfer.
    pub growth_notices: crate::state::entities::GrowthNotices,
    /// Jobs at the end of this city's activation, including repeated specialists.
    pub worked_plots: Vec<PlotId>,
}

/// Owner results through faith, before collection or any city production.
/// Balances retain 1/6400 units. The tax bill is in display hundredths.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct OpeningSettlement {
    /// Gross rates sampled separately at science, tax, culture and faith.
    pub income_q8: economy::IncomeQ8,
    /// Opening gold after maintenance and siphoning in 1/6400 units.
    pub net_gold_precise: i64,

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
    p: &crate::state::Player,
) -> [PersonAccount; GreatPersonClass::COUNT] {
    use crate::state::income::CENT;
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
    /// unused Great Person points, in the same units as opening.income_q8.
    pub closing_income_q8: economy::IncomeQ8,
    pub gold_budget: treasury::GoldBudget,
}

pub fn forecast(
    world: crate::World<'_>,
    actor: PlayerId,
    order: Option<(CityId, ProductionItem)>,
) -> Option<PowerForecast> {
    project(world, actor, order).map(|(result, _)| result)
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
    world: crate::World<'_>,
    actor: PlayerId,
    city: CityId,
    item: ProductionItem,
) -> Option<OrderForecast> {
    let r = world.rules;
    let state = world.state;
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
    let (_, s) = project(world, actor, None)?;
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
        _ => economy::Currency::Faith
            .quote(r, &s, actor, city, item)
            .ok(),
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
    world: crate::World<'_>,
    actor: PlayerId,
    order: Option<(CityId, ProductionItem)>,
) -> Option<(PowerForecast, GameState)> {
    let r = world.rules;
    let state = world.state;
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
    // Keep all hypothetical writes (including random draws and reports) private.
    let mut projected = state.clone();
    let mut projection = world.runtime.projection();
    let mut w = projected.world_with_rules(r, &mut projection);
    if let Some((city, item)) = order {
        let cost =
            economy::city_production_cost_hundredths(r, state, state.cities().get(city)?, item);
        economy::queue::place_order(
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
    stockpile::trim(&mut w, actor);
    let result = activate_economy(&mut w, actor, Activation::Forecast { state, order })?;
    Some((result, projected))
}

/// Income through dispatch. All cities finish before any rebellion transfers ownership.
pub(crate) fn activate_economy(
    w: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    scope: Activation,
) -> Option<PowerForecast> {
    let r = w.rules();
    let mut roster = std::mem::take(&mut w.runtime_mut().scratch.opening);
    let opening = engine::opening_income(w, actor, &mut roster, scope);
    let extracted = engine::activate_components(w, actor, scope)?;
    let opening_expedition_speed = match scope {
        Activation::Forecast { .. } => progression::space::speed(r, w.state(), actor),
        Activation::Live => {
            engine::turn::record_stats(w, actor);
            0
        }
    };
    progression::activate_era(w, actor);
    if scope.is_live() {
        crate::combat::air::opening(w, actor);
    }
    let favor = w.state().players().get(actor)?.diplomatic_favor;
    let mut activation = Vec::new();
    let mut rebellions = Vec::new();
    // Each city sees its predecessors' completions, but pressure precedes all transfers.
    for (city, _) in roster.drain(..) {
        if let Activation::Forecast { state, .. } = scope {
            check_projection(state, w, actor)?;
        }
        let s = w.state();
        let output = economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city);
        let before = match scope {
            Activation::Live => None,
            Activation::Forecast { .. } => {
                Some(BeforeProduction::read(w.as_world(), city, output)?)
            }
        };
        let Some(mut step) = economy::settle_opening(w, city, output, scope) else {
            if !scope.is_live() {
                return None;
            }
            continue;
        };
        scope.before_loyalty(w, actor, city, &mut step)?;
        let transfer = economy::finish_city(w, city, step.output);
        if let Some(target) = transfer {
            rebellions.push((city, target));
        }
        if let Some(before) = before {
            activation.push(before.finish(w.as_world(), step, transfer.is_some())?);
        }
    }
    w.runtime_mut().scratch.opening = roster;
    for (city, target) in rebellions {
        scope.check_rebellion(actor, city)?;
        match crate::lifecycle::ownership::rebel(w, city, target) {
            Some(new_owner) => w.observe(crate::Observation::CityRebelled {
                city,
                previous_owner: actor,
                new_owner,
            }),
            None if !scope.is_live() => return None,
            None => {}
        }
    }
    if !scope.is_live() {
        if w.state().players().get(actor)?.cities.len() != activation.len() {
            economy::settlement::refresh_supply(w, actor);
        }
        super::refresh_demand(w, actor);
    }
    let deliveries = dispatch(w, actor, Some(extracted));
    match scope {
        Activation::Live => {
            economy::stockpile::check_notifications(w, actor);
            economy::trade::check_capacity_notification(w, actor);
            None
        }
        Activation::Forecast { state, .. } => {
            check_projection(state, w, actor)?;
            PowerForecast::close(
                w.as_world(),
                actor,
                state,
                opening?,
                opening_expedition_speed,
                favor,
                activation,
                deliveries,
            )
        }
    }
}

impl Activation<'_> {
    fn before_loyalty(
        self,
        w: &mut crate::WorldMut<'_>,
        actor: PlayerId,
        city: CityId,
        step: &mut economy::CityStep,
    ) -> Option<()> {
        if let Activation::Forecast { state, order } = self {
            if let Some((target, item)) = order
                && city == target
                && step.completed != Some(item)
            {
                return None;
            }
            check_projection(state, w, actor)?;
            if !loyalty::can_project(state, w.as_world(), city, step.output) {
                return None;
            }
        } else {
            // Production and growth can unlock policies before loyalty.
            #[cfg(feature = "native-replay")]
            let changed = engine::turn::apply_opening_policies(w, actor);
            #[cfg(not(feature = "native-replay"))]
            let changed = false;
            if changed || step.completed.is_some() {
                step.output = economy::opening_yields(
                    &mut crate::modifiers::YieldBatch::new(w.rules(), w.state()),
                    city,
                );
            }
        }

        Some(())
    }
    fn check_rebellion(self, actor: PlayerId, city: CityId) -> Option<()> {
        if let Activation::Forecast { state, .. } = self {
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
        }

        Some(())
    }
}

struct BeforeProduction {
    religion_before_production: Option<c6_core::ReligionId>,
    border_count: u16,
    preview: Option<PlotId>,
    before_production: CityPower,
    production_q8: i64,
}
impl BeforeProduction {
    fn read(world: crate::World<'_>, city: CityId, output: economy::OpeningYields) -> Option<Self> {
        let crate::World {
            rules: r, state: s, ..
        } = world;
        let c = s.cities().get(city)?;
        Some(Self {
            religion_before_production: c.majority_religion(),
            border_count: c.culture_border_count,
            preview: c.next_culture_plot,
            before_production: CityPower::read(
                r,
                s,
                c,
                super::free_power(r, s, c).max(0) as u16,
                output,
            ),
            production_q8: output.production_q8,
        })
    }
    fn finish(
        self,
        world: crate::World<'_>,
        step: economy::CityStep,
        rebelled: bool,
    ) -> Option<CityActivation> {
        let city = self.before_production.city;
        let crate::World {
            rules: r, state: s, ..
        } = world;

        let c = s.cities().get(city)?;
        Some(CityActivation {
            religion_before_production: self.religion_before_production,
            religion: c.majority_religion(),
            loyalty_q8: c.loyalty_q8(),
            rebelled,
            annexed: self
                .preview
                .filter(|_| c.culture_border_count > self.border_count),
            before_production: self.before_production,
            production_q8: self.production_q8,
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
        })
    }
}

impl PowerForecast {
    fn close(
        world: crate::World<'_>,
        actor: PlayerId,
        state: &GameState,
        opening: OpeningSettlement,
        opening_expedition_speed: u16,
        favor: i32,
        activation: Vec<CityActivation>,
        deliveries: Vec<Delivery>,
    ) -> Option<Self> {
        let crate::World {
            rules: r, state: s, ..
        } = world;

        let p = s.players().get(actor)?;
        let mut cities = Vec::with_capacity(p.cities.len());
        let budget = treasury::budget(r, s, actor, |city, opening| {
            let c = s.cities().get(city).unwrap();
            cities.push(CityPower::read(r, s, c, c.free_power_at_dispatch, opening));
        });
        let mut net_yields = budget.total.research();
        net_yields.gold = budget.gold.net() as i32;
        net_yields.faith = (Q8(budget.total.faith).trunc_hundredths()) as i32;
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
            great_people: person_accounts(r, s, p),
            closing_unused_faith_q8: budget.unused_faith_q8,
            opening,
            opening_expedition_speed,
            expedition_speed: progression::space::speed(r, s, actor),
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
        })
    }
}
/// Reject a new *type* even when no deposit exists. Testing the actual
/// map here would itself signal a hidden deposit through forecast availability.
fn check_projection(before: &GameState, w: &crate::WorldMut<'_>, actor: PlayerId) -> Option<()> {
    let rules = w.rules();
    let guard = &w.runtime().changes;
    if guard.random_access {
        return None;
    }

    if guard.diplomacy.contains(actor.index()) {
        for i in guard.diplomacy.iter_ones() {
            let minor = PlayerId::new(i as _);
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
    }
    let prior = before.players().get(actor)?.resource_knowledge();
    let now = w.state().players().get(actor)?.resource_knowledge();
    if rules
        .resources
        .iter()
        .any(|d| !prior.sees_resource(d) && now.sees_resource(d))
    {
        return None;
    }
    Some(())
}
