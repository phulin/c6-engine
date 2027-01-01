//! City activation, growth, borders, production progress and empire resource collection.

use super::production::Credit;
use super::{amenity_modifiers, city_housing, housing_growth_percent, reassign_citizens};
use crate::WorldMut;
use crate::diplomacy::loyalty::{self, Rebellion};
use crate::modifiers::Evaluation;
use crate::state::{GameState, ProductionItem};
use c6_core::{BitMask64, CityId, EntityId, PlayerId, PlotId};
use c6_core::{
    Precise,
    fixed::{CENT, TICK},
};
use c6_rules::{Channel, TargetKind};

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

/// City::Culture drops the fractional power term before speed scaling.
pub fn border_culture_cost_at_speed(k: u16, speed: c6_rules::GameSpeed) -> i32 {
    let whole = 10 + (6.0 * f64::from(k)).powf(f64::from(1.3_f32)) as i32;
    speed.adjust(whole) * 100
}

/// Activate a single city, including any resulting transfer. For a full
/// empire turn the engine defers all transfers until every city has
/// finished, so the same borders apply to each pressure calculation.
pub fn settle_city_activation(world: &mut WorldMut<'_>, city_id: CityId) -> Option<ProductionItem> {
    let opening = super::opening_yields(world.state(), city_id);
    let step = settle_opening(world, city_id, opening)?;
    if let Some(target) = finish_city(world, city_id, step.output) {
        crate::lifecycle::ownership::rebel(world, city_id, target);
    }
    step.completed
}

/// Start with the yields at the beginning of this city’s activation.
/// Completed production can still change housing and population before growth.
pub(crate) fn settle_opening(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    opening: super::OpeningYields,
) -> Option<CityStep> {
    let mut step = production_and_growth(world, city_id, opening)?;
    let c = world.state().cities().get(city_id)?;
    let territory = c.territory.len();
    let owner = c.owner;
    super::borders::activate(world, city_id, c.owner, step.output.income.culture);

    // Annexation reallocates workers. Otherwise loyalty can use the same
    // live, post-growth yields that Culture just read. Completions always
    // refresh the trend when a unit arrives.
    if world.state().cities().get(city_id)?.territory.len() != territory {
        allocate(world, owner, false);
        step.output = super::opening_yields(world.state(), city_id);
    }
    Some(step)
}

/// Cultural identity sees live post-growth jobs. The loyalty band it
/// selects already applies when citizens are reassigned.
pub(crate) fn finish_city(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    output: super::OpeningYields,
) -> Option<Rebellion> {
    let transfer = loyalty::settle(world, city_id, output);
    reassign_citizens(world, city_id);
    crate::combat::strikes::restore(world, city_id);
    if world
        .state()
        .cities()
        .get(city_id)
        .is_some_and(|c| c.used_project_charge)
    {
        world.set_city_used_project_charge(city_id, false);
    }
    super::power::free_source_changed(world, city_id);
    transfer
}

pub(crate) struct CityStep {
    pub completed: Option<ProductionItem>,
    pub output: super::OpeningYields,
}

/// BuildQueue::DoBuilds evaluates this city at its own turn, then
/// DoCityGrowth reads live yields. Only empire income uses the earlier
/// player-wide snapshot.
fn production_and_growth(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    opening: super::OpeningYields,
) -> Option<CityStep> {
    // (a) Production.
    let city = world.state().cities().get(city_id)?;
    let owner = city.owner;
    let luxuries = city.luxury_amenities;
    let projects = city.project_yields_q8;
    let front = city.active_order().map(|o| o.item);
    if city.production_salvage > 0 || city.project_yields_q8 != [0; 4] {
        world.apply_city_production_salvage(city_id);
    }
    let completed_item = apply_production(
        world,
        city_id,
        Credit::Turn {
            production_q8: opening.production_q8,
            overflow_cap_q8: opening.overflow_cap_q8,
        },
    );

    if completed_item.is_some() {
        // Connecting or repairing a resource changes allocations before
        // this city's growth and the next city's production.
        allocate(world, owner, false);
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
        super::opening_yields(world.state(), city_id)
    } else {
        opening
    };
    let housing = housing_growth_percent(city_housing(world.state(), city_id), c.population);
    let food_change_q8 = turn_food_q8(world.state(), c, growth, housing);
    let changed = change_food(world, city_id, food_change_q8 * TICK);

    // City::Culture reads the post-growth population, assignments and
    // happiness, even when the empire already received its opening yield.
    let output = if changed {
        super::opening_yields(world.state(), city_id)
    } else {
        growth
    };
    Some(CityStep {
        completed: completed_item,
        output,
    })
}

/// Force distribution for all living players, including after scenario setup.
pub fn reconcile_luxury_amenities(world: &mut WorldMut<'_>) {
    distribute(world, BitMask64(u64::MAX), true);
}

/// Inventory changes have already reached each recipient. Reallocate only
/// when the balance changed, preserving the order of simultaneous awards.
pub(crate) fn reconcile_resource_changes(world: &mut WorldMut<'_>) {
    let changes = &world.runtime().changes;
    let players = if changes.roster_changed {
        BitMask64(u64::MAX)
    } else {
        changes.supply
    };
    distribute(world, players, false);
}

fn distribute(world: &mut WorldMut<'_>, players: BitMask64, force: bool) {
    if !force {
        super::luxuries::monopolies::record(world);
    }
    let count = world.players().slot_count();
    for i in players.iter_ones().take_while(|&i| i < count) {
        let pid = PlayerId::from_index(i);
        if world.state().players().get(pid).is_some_and(|p| p.alive) {
            detach_lost_bonuses(world, pid);
            allocate(world, pid, force);
        }
    }
}

pub(crate) fn refresh_supply(world: &mut WorldMut<'_>, pid: PlayerId) {
    allocate(world, pid, false);
}

/// Site construction and removal update resource ownership before
/// successor production, growth, and other callbacks in the same operation.
pub(crate) fn site_supply_changed(w: &mut WorldMut<'_>, plot: PlotId) {
    let r = w.rules();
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
            .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
        {
            distribute(w, s.supply_recipients(owner), false);
        } else {
            refresh_supply(w, owner);
        }
    }
}

pub(crate) fn allocate_luxuries(world: &mut WorldMut<'_>, pid: PlayerId) {
    allocate(world, pid, true);
}

/// XP2 assigns the luxury with the highest amenity count first, ranking cities by
/// net amenities between types. Additional copies of ordinary luxuries do
/// not stack. The initial ranking excludes the entire
/// luxury component, including local sources that never enter the grant list.
fn allocate(world: &mut WorldMut<'_>, pid: PlayerId, force: bool) {
    allocate_with_bonus(world, pid, force, None);
}

/// A withdrawn city-state effect loses its attached district checks.
/// Regaining the lead creates new checks against the actual damage.
pub(crate) fn detach_lost_bonuses(world: &mut WorldMut<'_>, pid: PlayerId) {
    while let Some(kind) = world.state().players().get(pid).and_then(|p| {
        p.retained_district_bonuses()
            .iter()
            .find_map(|&(_, kind)| (!world.state().has_city_state_bonus(pid, kind)).then_some(kind))
    }) {
        world.detach_district_bonus(pid, kind);
    }
}

pub(crate) fn allocate_with_bonus(
    world: &mut WorldMut<'_>,
    pid: PlayerId,
    force: bool,
    prior: Option<(c6_rules::CityState, bool)>,
) {
    let rules = world.rules();
    let Some(player) = world.state().players().get(pid) else {
        return;
    };
    let cities = &player.cities;
    if cities.is_empty() {
        return;
    }
    let extra = Evaluation::for_player(world.state(), pid)
        .sum_i32(TargetKind::Player, Channel::OwnedLuxuryAmenities);
    let bonus = world
        .state()
        .has_city_state_bonus(pid, c6_rules::CityState::BuenosAires);
    let inventory = &world.state().derived().supply[pid.index()];
    let balances = || {
        inventory
            .active
            .iter_ones()
            .map(|i| {
                let k = rules.resource_order[i];
                (rules.resource(k), inventory.rows[1][k.index()])
            })
            .map(|(res, s)| crate::state::entities::AllocationResource {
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
    };
    let changed = !balances().eq(player.allocation_resources.iter().copied());
    if !force && !changed {
        return;
    }
    let updated = changed.then(|| balances().collect::<Vec<_>>());
    let current = updated.as_ref().unwrap_or(&player.allocation_resources);
    let mut resources = Vec::with_capacity(current.len());
    resources.extend(current.iter().filter_map(|b| {
        // ChangeBannedResource / ChangeNoCapResource update counters
        // only. A subsequent AllocateLuxuries reads the current term.
        let resolution = super::luxuries::resolution(world.state(), pid, b.kind);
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
    }));
    let mut recipients = Vec::with_capacity(cities.len());
    recipients.extend(player.cities_in_slot_order().filter_map(|cid| {
        let c = world.state().cities().get(cid)?;
        let net = if !resources.is_empty() && cities.len() > 1 {
            // Placement connects the center before population and
            // OnCityBuilt. Player city effects such as Retainers
            // have not attached yet, even with an escort on site.
            if c.population == 0 {
                world
                    .state()
                    .start_era()
                    .opening()
                    .settlement(c.first_city_at_founding)
                    .amenities
            } else {
                super::yields::amenities::allocation_base(world.state(), c, prior)
            }
        } else {
            0
        };
        Some((cid, net, 0i16, c.luxury_amenities))
    }));
    let mut allocations = Vec::with_capacity(player.luxury_allocations.len());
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
        world.set_luxury_allocations(pid, allocations);
    }
    if let Some(balances) = updated {
        world.set_allocation_resources(pid, balances);
    }
    for (cid, _, received, previous) in recipients {
        if received != previous {
            world.set_city_luxury_amenities(cid, received);
        }
    }
}

/// Credit production from either a turn or a one-time harvest, consuming overflow once.
pub fn credit_production(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    gain: i32,
) -> Option<ProductionItem> {
    apply_production(world, city_id, Credit::Yield(gain))
}

/// GrantProductionInCity has KeepOverflow=false for the stock Great
/// Person rushes. Cap the new overflow inside AddProgress so completion
/// hooks and subsequent orders never see the excess.
pub(crate) fn grant_production(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    amount: i32,
) -> Option<ProductionItem> {
    apply_production(world, city_id, Credit::Grant(amount))
}

pub(super) fn discard_invalid_orders(world: &mut WorldMut<'_>, city_id: CityId) {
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
        world.remove_city_order(city_id, 0);
        super::queue::activate_front(world, city_id);
    }
}

/// Copies from one production queue completion. Immediate city grants
/// and purchases bypass this step.
pub fn trained_copies(s: &GameState, city: CityId, kind: c6_core::UnitKind) -> i32 {
    if s.cities().get(city).is_none() {
        return 0;
    }
    let mut ctx = Evaluation::for_city(s, city);
    ctx.target = Some(kind);
    1 + i32::from(ctx.has_flag(c6_rules::RuleFlag::DoubleUnitTraining))
}

pub(super) fn apply_production(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    gain: Credit,
) -> Option<ProductionItem> {
    let rules = world.rules();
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
        discard_invalid_orders(world, city_id);
    }
    let instant_yield = matches!(gain, Credit::Yield(_));
    let finished = super::production::invest(world, city_id, gain);
    if let Some(completion) = finished {
        let item = completion.item;
        if let Some(kind) = item.unit() {
            trained_yields(world, city_id, kind);
        }
        let trained = super::construction::finish_funded(world, city_id, item);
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
                world.add_training_report(city.owner, city_id, kind, id);
            }
        };
        report(world, trained);
        // CheckIfDistrictFinished wins the river race. Immediate
        // CreateDistrict (a purchased district) skips this step.
        if let ProductionItem::District { kind, plot } = item
            && rules.district(kind).role == c6_rules::DistrictRole::Dam
        {
            super::queue::finish_dam(world, city_id, kind, plot);
        }
        // CheckIfUnitFinished dispatches every copy before the new
        // front can reserve resources, place a site or become invalid.
        if let Some(kind) = item.unit()
            && trained_copies(world.state(), city_id, kind) > 1
        {
            trained_yields(world, city_id, kind);
            let copy = super::construction::grant_formation(world, city_id, kind, item.rank());
            report(world, copy);
        }
        // CheckIfUnitFinished charges once after all creation signals.
        if let Some(kind) = item.unit() {
            super::construction::pay_population(world, city_id, kind);
            unit_creation_population(world, city_id, kind);
        }
        super::queue::activate_front(world, city_id);
        return Some(item);
    }
    None
}

// Even a zero adjustment dispatches ChangePopulation and retries idle
// workers. Production checks after the ordinary cost, purchases before it.
pub(super) fn unit_creation_population(
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::UnitKind,
) {
    let c = w.state().cities().get(city).unwrap();
    let mut ctx = Evaluation::for_city(w.state(), city);
    ctx.target = Some(kind);
    let change = ctx.sum_i32(TargetKind::City, Channel::PopulationOnTraining);
    let population = i32::from(c.population) + change;
    if population >= 2 {
        crate::progression::religion::benefits::change_population(w, city, population as u16);
    }
}

// Award once for each queue completion copy, using base unit cost.
// Gold and Faith purchases do not pass through the production queue.
fn trained_yields(w: &mut WorldMut<'_>, city: CityId, kind: c6_core::UnitKind) {
    let r = w.rules();
    let def = r.unit(kind);
    if def.formation == c6_rules::FormationClass::Civilian {
        return;
    }
    let c = w.state().cities().get(city).unwrap();
    let owner = c.owner;
    let culture = Evaluation::for_city(w.state(), city)
        .sum_i32(TargetKind::City, Channel::TrainedCulturePercent);
    let cost = w.state().game_speed().adjust(def.cost);
    // BASILIKOI_PAIDES_SCIENCE_TRAINED_UNIT is a permanent grant.
    // It survives pillage and even the loss of the Encampment (52, T362 and T427).
    let grants = i32::from(c.lost_basilikoi_grants)
        + i32::from(c.has_building(c6_core::BuildingKind::BasilikoiPaides));
    if grants != 0 {
        crate::progression::instant_science(w, owner, cost * 25 * grants);
    }
    if culture > 0 {
        // ScaleByPercentage truncates to Q8 after speed adjusts the integer base cost.
        let ticks = i64::from(cost) * i64::from(culture) * 256 / 100;
        crate::progression::instant_culture_q8(w, owner, ticks);
    }
}

pub fn credit_food(world: &mut WorldMut<'_>, city_id: CityId, delta_food: i32) -> bool {
    change_food(world, city_id, i64::from(delta_food) * CENT)
}

fn turn_food_q8(
    state: &GameState,
    c: &crate::state::City,
    opening: super::OpeningYields,
    housing: i32,
) -> i64 {
    let surplus = opening.surplus_q8(c.population);
    if surplus > 0 {
        surplus * i64::from(growth_q8(state, c, opening.amenities, housing)) >> 8
    } else {
        surplus
    }
}

/// Current food rate in Q8 under the city's existing assignments.
pub fn city_food_change_q8(state: &GameState, id: CityId) -> Option<i64> {
    let c = state.cities().get(id)?;
    let opening = super::opening_yields(state, id);
    let housing = housing_growth_percent(city_housing(state, id), c.population);
    Some(turn_food_q8(state, c, opening, housing))
}

fn growth_q8(state: &GameState, c: &crate::state::City, net: i32, housing: i32) -> i32 {
    let ctx = Evaluation::for_city(state, c.id);
    let (happiness, _) = amenity_modifiers(net);
    let other = other_growth_q8(state, c);
    let base = (256 + happiness * 256 / 100 + other).max(0);
    let loyalty = 100 + ctx.sum_i32(TargetKind::City, Channel::LoyaltyGrowthPercent);
    base * housing / 100 * loyalty / 100
}

/// Each AdjustCityGrowth effect contributes its own signed Q8 fraction.
/// Housing and loyalty multiply the result after happiness is included.
pub(crate) fn other_growth_q8(state: &GameState, c: &crate::state::City) -> i32 {
    let ctx = Evaluation::for_city(state, c.id);
    let migration: i32 = match state
        .congress()
        .outcome(crate::state::congress::Target::Migration(c.owner))
    {
        Some(true) => 20,
        Some(false) => -20,
        None => 0,
    };
    let era = (state.start_era().opening().growth as f32 * 0.01 * 256.0) as i32;
    let other = ctx
        .matching(TargetKind::City, Channel::GrowthPercent)
        .map(|m| match m.def.op {
            c6_rules::ModifierOp::AddPercent(pct) => (pct * 256).div_euclid(100),
            _ => 0,
        })
        .sum::<i32>();
    other + c.growth_rounding_q8 + (migration * 256).div_euclid(100) + era
}

// Shared precision for externally credited hundredths and Q8 turn growth.

fn change_food(world: &mut WorldMut<'_>, city_id: CityId, delta: i64) -> bool {
    let speed = world.state().game_speed();
    let threshold = |pop| i64::from(food_threshold_at_speed(pop, speed)) * CENT;
    let mut pop_changed = false;
    let Some(c) = world.cities().get(city_id) else {
        return false;
    };
    let mut population = c.population;
    let mut food = Precise::from_parts(c.food_stored, c.food_fraction).0 + delta;
    if food >= threshold(population) {
        food -= threshold(population);
        population = population.saturating_add(1);
        let next = threshold(population);
        if food > next {
            food = next - 100 * CENT;
        }
        pop_changed = true;
    } else if food < 0 {
        if population > 1 {
            population -= 1;
            world.set_city_food(
                city_id,
                food.div_euclid(CENT) as i32,
                food.rem_euclid(CENT) as u8,
            );
            crate::progression::religion::benefits::change_population(world, city_id, population);
            food = (threshold(population) + delta).max(0);
            world.set_city_food(city_id, (food / CENT) as i32, (food % CENT) as u8);
            return true;
        } else {
            food = 0;
        }
    }
    world.set_city_food(city_id, (food / CENT) as i32, (food % CENT) as u8);
    if pop_changed {
        crate::progression::religion::benefits::change_population(world, city_id, population);
    }
    pop_changed
}

/// City::Gold::GetPurchasablePlots lists only sites bordering this city,
/// in city index order. Affordability is checked separately at execution.
pub fn purchasable_plots<'a>(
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
        .flat_map(move |c| state.city_plots(c.id).skip(1))
        .filter(move |&plot| {
            board.owner(plot).is_none()
                && geometry
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|p| board.city_owner(p) == Some(city))
                && plot_purchase_cost(state, actor, city, plot).is_some()
        })
}

pub(crate) fn purchase_plot(world: &mut WorldMut<'_>, city: CityId, plot: PlotId, cost: i64) {
    let owner = world.state().cities().get(city).unwrap().owner;
    world.change_gold(owner, -cost);
    super::borders::annex(world, city, plot);
    crate::progression::boosts::improvement(world, plot, false);
}

/// City::Gold::GetPlotPurchaseCost, in hundredths of gold.
/// Adjacency is to any territory of the owner, including another city.
pub fn plot_purchase_cost(
    state: &GameState,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
) -> Option<i64> {
    // Only the full civilization level can annex plots using gold.
    if state.players().get(actor)?.kind != crate::state::PlayerKind::Major {
        return None;
    }
    plot_quote(state, actor, city, plot)
}
pub fn plot_quote(state: &GameState, actor: PlayerId, city: CityId, plot: PlotId) -> Option<i64> {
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
    let mut cost = base + 4 * base * super::actions::progress_percent(state, actor) / 100;
    cost = i64::from(state.game_speed().adjust(cost as i32));
    // Purchase divisor is applied before the card, never after it.
    cost -= cost % 5;
    let pct = Evaluation::for_city(state, city).sum_i32(TargetKind::City, Channel::PlotCostPercent);
    cost = cost * (100 + i64::from(pct)) / 100;
    if state.players().get(actor)?.leader == Some(c6_rules::Leader::Laurier)
        && matches!(
            board.terrain(plot),
            c6_rules::Terrain::Tundra | c6_rules::Terrain::Snow
        )
    {
        cost /= 2;
    }
    (cost > 0).then_some(cost * 100)
}
