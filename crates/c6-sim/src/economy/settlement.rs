//! City activation, growth, borders, production progress and empire resource collection.

use super::production::{CityTurn, Credit};
use super::{amenity_modifiers, city_housing, housing_growth_percent, reassign_citizens};
use crate::diplomacy::loyalty::{self, Rebellion};
use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{CityId, EntityId, PlayerId, PlotId};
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

/// Activate a single city, including any resulting transfer. For a full
/// empire turn the engine defers all transfers until every city has
/// finished, so the same borders apply to each pressure calculation.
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
    let step = settle_opening(rules, world, runtime, city_id, opening)?;
    // The caller's spatial index predates production. A newly completed
    // unit can already supply martial law during this activation.
    let refreshed = step
        .completed
        .is_some()
        .then(|| SimRuntime::rebuild(world.state()));
    if let Some(target) = finish_city(
        rules,
        world,
        refreshed.as_ref().unwrap_or(runtime),
        city_id,
        step.output,
    ) {
        crate::lifecycle::ownership::rebel(rules, world, city_id, target);
    }
    step.completed
}

/// Start with the yields at the beginning of this city’s activation.
/// Completed production can still change housing and population before growth.
pub(crate) fn settle_opening(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    opening: super::OpeningYields,
) -> Option<CityStep> {
    through_borders(rules, world, runtime, city_id, opening, CityTurn::Live)
}

pub(super) fn through_borders(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    opening: super::OpeningYields,
    turn: CityTurn,
) -> Option<CityStep> {
    let mut step = production_and_growth(rules, world, runtime, city_id, opening, turn)?;
    let c = world.state().cities().get(city_id)?;
    let territory = c.territory.len();
    let owner = c.owner;
    super::borders::activate(
        rules,
        world,
        city_id,
        c.owner,
        step.output.income.culture,
        turn,
    )?;

    // Annexation reallocates workers. Otherwise loyalty can use the same
    // live, post-growth yields that Culture just read. Completions always
    // refresh again in the engine after publishing unit arrivals.
    if world.state().cities().get(city_id)?.territory.len() != territory {
        allocate(rules, world, owner, false);
        step.output = super::opening_yields(
            &mut modifiers::YieldBatch::new(rules, world.state()),
            city_id,
        );
    }
    Some(step)
}

/// Cultural identity sees live post-growth jobs. The loyalty band it
/// selects already applies when citizens are reassigned.
pub(crate) fn finish_city(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    output: super::OpeningYields,
) -> Option<Rebellion> {
    let transfer = loyalty::settle(rules, world, runtime, city_id, output);
    reassign_citizens(rules, world, city_id);
    crate::combat::strikes::restore(world, city_id);
    if world
        .state()
        .cities()
        .get(city_id)
        .is_some_and(|c| c.used_project_charge)
    {
        world.edit_city(city_id, |c| c.used_project_charge = false);
    }
    super::power::free_source_changed(rules, world, city_id);
    transfer
}

pub(crate) struct CityStep {
    pub receipt: Option<crate::GameEvent>,
    pub completed: Option<ProductionItem>,
    pub food_change_q8: i64,
    pub output: super::OpeningYields,
}

/// BuildQueue::DoBuilds evaluates this city at its own turn, then
/// DoCityGrowth reads live yields. Only empire income uses the earlier
/// player-wide snapshot.
fn production_and_growth(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    opening: super::OpeningYields,
    turn: CityTurn,
) -> Option<CityStep> {
    // (a) Production.
    let city = world.state().cities().get(city_id)?;
    let owner = city.owner;
    let luxuries = city.luxury_amenities;
    let projects = city.project_yields_q8;
    let front = city.active_order().map(|o| o.item);
    if city.production_salvage > 0 || city.project_yields_q8 != [0; 4] {
        world.edit_city(city_id, |c| {
            c.project_yields_q8 = [0; 4];
            c.production_overflow = c
                .production_overflow
                .saturating_add(std::mem::take(&mut c.production_salvage));
        });
    }
    let mut receipt = None;
    let completed_item = apply_production(
        rules,
        world,
        runtime,
        city_id,
        Credit::Turn {
            turn,
            receipt: &mut receipt,
            production_q8: opening.production_q8,
            overflow_cap_q8: opening.overflow_cap_q8,
        },
    );

    if completed_item.is_some() {
        // Connecting or repairing a resource changes allocations before
        // this city's growth and the next city's production.
        allocate(rules, world, owner, false);
    }
    // Growth reads the live food yield after production. A completed
    // granary contributes food as well as housing on its first turn.
    // DoBuilds also replaces the previous activation's project credit,
    // even if the current order is still in progress.
    let c = world.state().cities().get(city_id)?;
    let growth = if completed_item.is_some()
        || luxuries != c.luxury_amenities
        || projects != c.project_yields_q8
        || front != c.active_order().map(|o| o.item)
    {
        super::opening_yields(
            &mut modifiers::YieldBatch::new(rules, world.state()),
            city_id,
        )
    } else {
        opening
    };
    let housing = housing_growth_percent(city_housing(rules, world.state(), city_id), c.population);
    let food_change_q8 = turn_food_q8(rules, world.state(), c, growth, housing);
    let changed = change_food(rules, world, city_id, food_change_q8 * TICK);

    // City::Culture reads the post-growth population, assignments and
    // happiness, even when the empire already received its opening yield.
    let output = if changed {
        super::opening_yields(
            &mut modifiers::YieldBatch::new(rules, world.state()),
            city_id,
        )
    } else {
        growth
    };
    // DoCityGrowth keeps the applied rate for food warnings, even if the
    // city just lost a citizen. Housing and amenities use the new population.
    let c = world.state().cities().get(city_id)?;
    let housing = if changed {
        housing_growth_percent(city_housing(rules, world.state(), city_id), c.population)
    } else {
        housing
    };
    use c6_state::delta::GrowthWarning;
    let previous = c.growth_notices;
    let suggest_food = !c.citizen_focus.masks().0.food;
    let mut notices = previous;
    let now = world.state().turn();
    let mut warn = |last: &mut Option<u32>, warning| {
        if last.is_none_or(|t| now.saturating_sub(t) >= 10) {
            *last = Some(now);
            if matches!(turn, CityTurn::Live) {
                world.report_growth_warning(city_id, warning);
            }
        }
    };
    if food_change_q8 < 0 {
        warn(&mut notices.starvation, GrowthWarning::Starvation);
    } else if food_change_q8 == 0 && suggest_food {
        warn(&mut notices.food_focus, GrowthWarning::FoodFocus);
    }
    if housing < 100 {
        warn(&mut notices.housing, GrowthWarning::Housing);
    }
    if output.amenities < 0 {
        warn(&mut notices.amenities, GrowthWarning::Amenities);
    }
    if notices != previous {
        world.edit_city(city_id, |c| c.growth_notices = notices);
    }
    Some(CityStep {
        receipt,
        completed: completed_item,
        food_change_q8,
        output,
    })
}

/// Force distribution for all living players, including after scenario setup.
pub fn reconcile_luxury_amenities(rules: &CompiledRules, world: &mut WorldMut<'_>) {
    distribute(rules, world, true);
}

/// General plot and diplomacy deltas can signal a change in supply. They
/// do not, by themselves, redistribute the owner's existing allocations.
pub(crate) fn reconcile_resource_changes(rules: &CompiledRules, world: &mut WorldMut<'_>) {
    super::luxuries::monopolies::record(rules, world);
    distribute(rules, world, false);
}

fn distribute(rules: &CompiledRules, world: &mut WorldMut<'_>, force: bool) {
    let player_ids: Vec<PlayerId> = world
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id)
        .collect();

    for pid in player_ids {
        detach_lost_bonuses(world, pid);
        allocate(rules, world, pid, force);
    }
}

pub(crate) fn refresh_supply(rules: &CompiledRules, world: &mut WorldMut<'_>, pid: PlayerId) {
    allocate(rules, world, pid, false);
}

/// Site construction and removal update resource ownership before
/// successor production, growth, and other callbacks in the same operation.
pub(crate) fn site_supply_changed(r: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId) {
    let s = w.state();
    let b = s.board();
    if let Some(resource) = b.resource(plot)
        && matches!(
            r.resource(resource).class,
            c6_rules::ResourceClass::Bonus | c6_rules::ResourceClass::Luxury
        )
        && let Some(owner) = b.owner(plot)
    {
        if s.players()
            .get(owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::CityState)
        {
            reconcile_resource_changes(r, w);
        } else {
            refresh_supply(r, w, owner);
        }
    }
}

pub(crate) fn allocate_luxuries(rules: &CompiledRules, world: &mut WorldMut<'_>, pid: PlayerId) {
    allocate(rules, world, pid, true);
}

/// XP2 assigns the luxury with the highest amenity count first, ranking cities by
/// net amenities between types. Additional copies of ordinary luxuries do
/// not stack. The initial ranking excludes the entire
/// luxury component, including local sources that never enter the grant list.
fn allocate(rules: &CompiledRules, world: &mut WorldMut<'_>, pid: PlayerId, force: bool) {
    allocate_with_bonus(rules, world, pid, force, None);
}

/// A withdrawn city-state effect loses its attached district checks.
/// Regaining the lead creates new checks against the actual damage.
pub(crate) fn detach_lost_bonuses(world: &mut WorldMut<'_>, pid: PlayerId) {
    while let Some(kind) = world.state().players().get(pid).and_then(|p| {
        p.retained_district_bonuses()
            .iter()
            .find_map(|&(_, kind)| (!world.state().has_city_state_bonus(pid, kind)).then_some(kind))
    }) {
        world.player_mut(pid).unwrap().detach_district_bonus(kind);
    }
}

pub(crate) fn allocate_with_bonus(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    pid: PlayerId,
    force: bool,
    prior: Option<(c6_rules::CityState, bool)>,
) {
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
    let bonus = world
        .state()
        .has_city_state_bonus(pid, c6_rules::CityState::BuenosAires);
    let available = super::luxuries::gather(rules, world.state(), player, true);
    let balances: Vec<_> = rules
        .resource_order
        .iter()
        .map(|&k| (rules.resource(k), available[k.index()]))
        .filter(|(_, s)| *s != super::luxuries::Supply::default())
        .map(|(res, s)| c6_state::entities::AllocationResource {
            kind: res.kind,
            owned: s.domestic - s.exported,
            exported: s.exported,
            imported: s.imported,
            extra: if res.class == c6_rules::ResourceClass::Bonus {
                i32::from(bonus)
            } else {
                extra
            },
        })
        .collect();
    let changed = player.allocation_resources != balances;
    if !force && !changed {
        return;
    }
    let mut resources: Vec<_> = balances
        .iter()
        .filter_map(|b| {
            // ChangeBannedResource / ChangeNoCapResource update counters
            // only. A subsequent AllocateLuxuries reads the current term.
            let resolution = world
                .state()
                .congress()
                .outcome(c6_state::congress::Target::Luxury(b.kind));
            if (b.owned <= 0 && b.imported <= 0) || resolution == Some(false) {
                return None;
            }
            // ChangeResourceAmount debits the domestic account at export.
            // A pillaged supplier can owe copies. The uncapped resolution
            // multiplies by signed availability, unlike ordinary access.
            let copies = if resolution == Some(true) {
                b.owned + b.imported
            } else {
                1
            };
            let amount = i32::from(rules.resource(b.kind).amenities) * copies
                + if b.owned > 0 { b.extra } else { 0 };
            (amount > 0).then_some((amount as usize, copies > 1, b.kind))
        })
        .collect();
    let mut recipients: Vec<_> = player
        .cities_in_slot_order()
        .filter_map(|cid| {
            let c = world.state().cities().get(cid)?;
            let net = if !resources.is_empty() && cities.len() > 1 {
                let amenities = super::yields::amenities::amenities_before_token(
                    rules,
                    world.state(),
                    cid,
                    prior,
                );
                amenities.net() - amenities.luxuries
            } else {
                0
            };
            Some((cid, net, 0i16, c.luxury_amenities))
        })
        .collect();
    let mut allocations = Vec::new();
    if !recipients.is_empty() && !resources.is_empty() {
        super::luxuries::rank(&mut resources, |row| std::cmp::Reverse(row.0));
        for (n, repeat, kind) in resources {
            super::luxuries::rank(&mut recipients, |row| row.1 + i32::from(row.2));
            let len = recipients.len();
            for i in 0..if repeat { n } else { n.min(len) } {
                let recipient = &mut recipients[i % len];
                recipient.2 += 1;
                allocations.push((recipient.0, kind));
            }
        }
    }
    if allocations != player.luxury_allocations {
        *world.player_mut(pid).unwrap().luxury_allocations_mut() = allocations;
    }
    if changed {
        *world.player_mut(pid).unwrap().allocation_resources_mut() = balances;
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
    apply_production(rules, world, runtime, city_id, Credit::Yield(gain))
}

/// GrantProductionInCity has KeepOverflow=false for the stock Great
/// Person rushes. Cap the new overflow inside AddProgress so completion
/// hooks and subsequent orders never see the excess.
pub(crate) fn grant_production(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    amount: i32,
) -> Option<ProductionItem> {
    apply_production(rules, world, runtime, city_id, Credit::Grant(amount))
}

pub(super) fn discard_invalid_orders(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
) {
    // Queued orders may become illegal after pillage, capture, obsolescence or a rival wonder.
    while let Some(order) = world
        .state()
        .cities()
        .get(city_id)
        .and_then(|c| c.active_order())
    {
        // AddProgress only rechecks construction here. UpdateDistrictProgress
        // pops an occupied zone after putting the credit in its own account.
        if order.item.unit().is_some()
            || matches!(
                order.item,
                ProductionItem::Project(_)
                    | ProductionItem::District { .. }
                    | ProductionItem::RepairDistrict(_)
            )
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

/// Copies from one production queue completion. Immediate city grants
/// and purchases bypass this step.
pub fn trained_copies(
    r: &CompiledRules,
    s: &GameState,
    city: CityId,
    kind: c6_core::UnitKind,
) -> i32 {
    let Some(c) = s.cities().get(city) else {
        return 0;
    };
    let mut ctx = EvalContext::for_city(c.owner, city);
    ctx.target_unit_kind = Some(kind);
    1 + i32::from(modifiers::has_flag(
        r,
        s,
        c6_rules::RuleFlag::DoubleNavalTraining,
        &ctx,
    ))
}

pub(super) fn apply_production(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    gain: Credit<'_>,
) -> Option<ProductionItem> {
    // AddProgress checks the building before *every* credit, including
    // unit commands and instant production. If it pops the order, the next
    // item receives the credit with the original overflow cap.
    if matches!(gain, Credit::Yield(_) | Credit::Turn { .. })
        || world
            .state()
            .cities()
            .get(city_id)?
            .active_order()
            .is_some_and(|o| {
                matches!(
                    o.item,
                    ProductionItem::Wonder { .. }
                        | ProductionItem::Building(_)
                        | ProductionItem::RepairBuilding(_)
                )
            })
    {
        discard_invalid_orders(rules, world, city_id);
    }
    let turn = match gain {
        Credit::Turn { turn, .. } => turn,
        _ => CityTurn::Live,
    };
    let instant_yield = matches!(gain, Credit::Yield(_));
    let finished = super::production::invest(rules, world, city_id, gain);
    if let Some(completion) = finished {
        let item = completion.item;
        if let Some(kind) = item.unit() {
            trained_yields(rules, world, city_id, kind);
        }
        let trained = super::construction::finish_order(rules, world, runtime, city_id, item, turn);
        completion.pop_district(world, city_id);
        let report = |world: &mut WorldMut<'_>, trained| {
            // A harvest can finish training after activation. The new unit
            // waits for its first turn (Standard 78116, 78132, 81496).
            if instant_yield && let Some(id) = trained {
                crate::movement::finish_unit_moves(world, id);
            }
            if let (Some(kind), Some(id)) = (item.unit(), trained)
                && let Some(city) = world.state().cities().get(city_id)
            {
                world
                    .player_mut(city.owner)
                    .unwrap()
                    .training_reports_mut()
                    .push((city_id, kind, id));
            }
        };
        report(world, trained);
        // CheckIfDistrictFinished wins the river race. Immediate
        // CreateDistrict (a purchased district) skips this step.
        if let ProductionItem::District { kind, plot } = item
            && rules.district(kind).role == c6_rules::DistrictRole::Dam
        {
            super::queue::finish_dam(rules, world, city_id, kind, plot);
        }
        // CheckIfUnitFinished dispatches every copy before the new
        // front can reserve resources, place a site or become invalid.
        if let Some(kind) = item.unit()
            && trained_copies(rules, world.state(), city_id, kind) > 1
        {
            trained_yields(rules, world, city_id, kind);
            let copy =
                super::construction::grant_formation(rules, world, city_id, kind, item.rank());
            report(world, copy);
        }
        // CheckIfUnitFinished charges once after all creation signals.
        if let Some(kind) = item.unit() {
            super::construction::pay_population(rules, world, city_id, kind);
            unit_creation_population(rules, world, city_id, kind);
        }
        super::queue::activate_front(rules, world, city_id);
        return Some(item);
    }
    None
}

// Even a zero adjustment dispatches ChangePopulation and retries idle
// workers. Production checks after the ordinary cost, purchases before it.
pub(super) fn unit_creation_population(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::UnitKind,
) {
    let c = w.state().cities().get(city).unwrap();
    let mut ctx = EvalContext::for_city(c.owner, city);
    ctx.target_unit_kind = Some(kind);
    let change = modifiers::sum_i32(
        r,
        w.state(),
        TargetKind::City,
        Channel::PopulationOnTraining,
        &ctx,
    );
    let population = i32::from(c.population) + change;
    if population >= 2 {
        crate::progression::religion::benefits::change_population(r, w, city, population as u16);
    }
}

// Award once for each queue completion copy, using base unit cost.
// Gold and Faith purchases do not pass through the production queue.
fn trained_yields(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, kind: c6_core::UnitKind) {
    let def = r.unit(kind);
    if def.formation == c6_rules::FormationClass::Civilian {
        return;
    }
    let owner = w.state().cities().get(city).unwrap().owner;
    let percent = |channel| {
        modifiers::sum_i32(
            r,
            w.state(),
            TargetKind::City,
            channel,
            &EvalContext::for_city(owner, city),
        )
    };
    let science = percent(Channel::TrainedSciencePercent);
    let culture = percent(Channel::TrainedCulturePercent);
    let cost = w.state().game_speed().adjust(def.cost);
    if science > 0 {
        crate::progression::instant_science(r, w, owner, cost * science);
    }
    if culture > 0 {
        // ScaleByPercentage truncates to Q8 after speed adjusts the integer base cost.
        let ticks = i64::from(cost) * i64::from(culture) * 256 / 100;
        crate::progression::instant_culture_q8(r, w, owner, ticks);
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
    change_food(rules, world, city_id, i64::from(delta_food) * CENT)
}

fn turn_food_q8(
    rules: &CompiledRules,
    state: &GameState,
    c: &c6_state::City,
    opening: super::OpeningYields,
    housing: i32,
) -> i64 {
    let surplus = opening.surplus_q8(c.population);
    if surplus > 0 {
        surplus * i64::from(growth_q8(rules, state, c, opening.amenities, housing)) >> 8
    } else {
        surplus
    }
}

/// City growth at current assignments and modifiers. Production completions
/// and other effects before the growth step may change this rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrowthForecast {
    pub surplus_q8: i64,
    pub change_q8: i64,
    pub turns_until_growth: Option<i32>,
    pub turns_until_starvation: Option<i32>,
}

/// The displayed timers divide in Q8 before taking the ceiling. Starvation
/// counts down to an empty bar. Population only falls once the bar is negative.
pub fn growth_forecast(
    rules: &CompiledRules,
    state: &GameState,
    id: CityId,
) -> Option<GrowthForecast> {
    let c = state.cities().get(id)?;
    let opening = super::opening_yields(&mut modifiers::YieldBatch::new(rules, state), id);
    let housing = housing_growth_percent(city_housing(rules, state, id), c.population);
    let change = turn_food_q8(rules, state, c, opening, housing);
    let stored = i64::from(c.food_stored) * CENT + i64::from(c.food_fraction);
    let turns = |amount: i64| {
        let ratio = amount * 256 / (change.abs() * TICK);
        ((ratio + 255) >> 8) as i32
    };
    Some(GrowthForecast {
        surplus_q8: opening.surplus_q8(c.population),
        change_q8: change,
        turns_until_growth: (change > 0).then(|| {
            let cost = i64::from(food_threshold_at_speed(c.population, state.game_speed())) * CENT;
            turns(cost - stored)
        }),
        turns_until_starvation: (change < 0 && c.population >= 2)
            .then(|| if stored == 0 { 1 } else { turns(stored) }),
    })
}

fn growth_q8(
    rules: &CompiledRules,
    state: &GameState,
    c: &c6_state::City,
    net: i32,
    housing: i32,
) -> i32 {
    let ctx = EvalContext::for_city(c.owner, c.id);
    let (happiness, _) = amenity_modifiers(net);
    let other = other_growth_q8(rules, state, c);
    let base = (256 + happiness * 256 / 100 + other).max(0);
    let loyalty = 100
        + modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::LoyaltyGrowthPercent,
            &ctx,
        );
    base * housing / 100 * loyalty / 100
}

/// Each AdjustCityGrowth effect contributes its own signed Q8 fraction.
/// Housing and loyalty multiply the result after happiness is included.
pub(crate) fn other_growth_q8(rules: &CompiledRules, state: &GameState, c: &c6_state::City) -> i32 {
    let ctx = EvalContext::for_city(c.owner, c.id);
    let migration: i32 = match state
        .congress()
        .outcome(c6_state::congress::Target::Migration(c.owner))
    {
        Some(true) => 20,
        Some(false) => -20,
        None => 0,
    };
    let era = (state.start_era().opening().growth as f32 * 0.01 * 256.0) as i32;
    let other =
        modifiers::matching_modifiers(rules, state, TargetKind::City, Channel::GrowthPercent, &ctx)
            .map(|m| match m.def.op {
                c6_rules::ModifierOp::AddPercent(pct) => (pct * 256).div_euclid(100),
                _ => 0,
            })
            .sum::<i32>();
    other + c.growth_rounding_q8 + (migration * 256).div_euclid(100) + era
}

// Shared precision for externally credited hundredths and Q8 turn growth.
pub(super) const CENT: i64 = 64;
pub(super) const TICK: i64 = 25;

fn change_food(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
    delta: i64,
) -> bool {
    let speed = world.state().game_speed();
    let threshold = |pop| i64::from(food_threshold_at_speed(pop, speed)) * CENT;
    let mut pop_changed = false;
    crate::progression::religion::benefits::change(rules, world, city_id, |c| {
        let mut food = i64::from(c.food_stored) * CENT + i64::from(c.food_fraction) + delta;
        if food >= threshold(c.population) {
            food -= threshold(c.population);
            c.population = c.population.saturating_add(1);
            let next = threshold(c.population);
            if food > next {
                food = next - 100 * CENT;
            }
            pop_changed = true;
        } else if food < 0 {
            if c.population > 1 {
                c.population -= 1;
                // AddGrowth charges this turn's entire deficit to the new bar.
                food = (threshold(c.population) + delta).max(0);
                pop_changed = true;
            } else {
                food = 0;
            }
        }
        c.food_stored = (food / CENT) as i32;
        c.food_fraction = (food % CENT) as u8;
    });

    pop_changed
}

/// City::Gold::GetPurchasablePlots lists only sites bordering this city,
/// in city index order. Affordability is checked separately at execution.
pub fn purchasable_plots<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    actor: PlayerId,
    city: CityId,
) -> impl Iterator<Item = PlotId> + 'a {
    let board = state.board();
    let geometry = board.geometry();
    state
        .cities()
        .get(city)
        .filter(move |c| c.owner == actor)
        .into_iter()
        .flat_map(move |c| geometry.city_plots(c.plot).skip(1))
        .filter(move |&plot| {
            board.owner(plot).is_none()
                && geometry
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|p| board.city_owner(p) == Some(city))
                && plot_purchase_cost(rules, state, actor, city, plot).is_some()
        })
}

pub(crate) fn purchase_plot(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    plot: PlotId,
    cost: i64,
) {
    let owner = world.state().cities().get(city).unwrap().owner;
    world.player_mut(owner).unwrap().change_gold(-cost);
    super::borders::annex(rules, world, city, plot);
    world.report_city_plot(city, plot, c6_state::delta::CityPlotChange::Purchased);
    crate::progression::boosts::improvement(rules, world, plot, false);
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
