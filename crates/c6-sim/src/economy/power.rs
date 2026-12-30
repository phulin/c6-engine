//! Pay military upkeep before dispatching regional power plants. A plant's
//! leftover generation can supply other eligible cities during this activation.
use crate::WorldMut;
use crate::climate::{Usage, consume};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{BitMask64, CityId, PlayerId, ResourceKind};
use c6_rules::CompiledRules;

mod harbors;
pub(crate) use harbors::{Cardiff, building_change};
mod forecast;
pub use forecast::*;

// XP2 Units::DoTurnActivate truncates to a whole percentage before
// converting it to Q8 and scaling by UNIT_MAX_STR_REDUCTION_INSUFFICIENT_RESOURCES.
fn reduction(deficit: i32, demand: i32) -> i32 {
    let percent = i64::from(deficit) * 100 / i64::from(demand);
    ((percent * 256 / 100) * 20 / 256) as i32
}

pub(crate) fn military_upkeep(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(player) = world.state().players().get(actor) else {
        return;
    };
    let pay = player.kind == crate::state::PlayerKind::Major;
    let held = super::stockpile::reserved(player);
    let count = player.units.len();
    let mut needs_update = false;
    let mut demand = [0i32; 64];
    let mut request = |kind| {
        let def = rules.unit(kind);
        if let Some(res) = def.prereq_resource {
            demand[res.index()] += i32::from(def.resource_upkeep);
        }
    };
    for kind in player.delayed_fuel_consumers() {
        request(kind);
    }
    for &id in &player.units {
        let Some(unit) = world.state().units().get(id) else {
            continue;
        };
        needs_update |= unit.fuel_penalty > 0;
        if !world.state().unit_grants(id).ignore_resource_maintenance {
            request(unit.kind);
        }
    }
    let mut penalties = [0i32; 64];
    let requested = demand;
    {
        let Some(mut player) = world.player_mut(actor) else {
            return;
        };
        // XP2 samples requests before capping payments. A unit created
        // during production first contributes at the next activation.
        super::stockpile::record_rates(player.unit_demand_mut(), &requested);
        if !pay {
            return;
        }
        let mut shortages = BitMask64::EMPTY;
        for (i, (stock, needed)) in player
            .strategic_stock_mut()
            .iter_mut()
            .zip(demand)
            .enumerate()
        {
            if needed == 0 {
                continue;
            }
            // XP2 deducts signed availability, even if the hold exceeds
            // current stock. This restores the hold, increases the deficit
            // beyond 100%, and emits no CO2 for a negative payment.
            let paid = needed.min(*stock - held[i]);
            *stock -= paid;
            demand[i] = paid;
            if paid < needed {
                shortages.insert(i);
                penalties[i] = reduction(needed - paid, needed);
                needs_update = true;
            }
        }
        player.set_shortages(shortages);
    }
    for (i, paid) in demand.into_iter().enumerate() {
        if paid > 0 {
            consume(
                rules,
                world,
                actor,
                c6_core::ResourceKind::new(i as u16),
                paid,
                Usage::Unit,
            );
        }
    }
    // Unit maintenance calls ChangeResourceAmount even for an empty
    // stockpile. This second allocation sees the newly applied park grants.
    if requested.iter().any(|&n| n > 0) {
        super::allocate_luxuries(rules, world, actor);
    }
    if !needs_update {
        return;
    }
    // Stamp only units already in service. A newly trained unit does not
    // inherit a deficit incurred before it was built.
    for i in 0..count {
        let Some(unit) = world
            .state()
            .players()
            .get(actor)
            .and_then(|p| world.state().units().get(p.units[i]))
        else {
            continue;
        };
        let def = rules.unit(unit.kind);
        let penalty = def
            .prereq_resource
            .filter(|k| def.resource_upkeep > 0 && requested[k.index()] > 0)
            .map_or(unit.fuel_penalty, |k| penalties[k.index()]);
        if penalty != unit.fuel_penalty {
            world.edit_unit(unit.id, |u| u.fuel_penalty = penalty);
        }
    }
}

struct Station<'a> {
    host: c6_core::CityId,
    plot: c6_core::PlotId,
    plant: &'a c6_rules::PowerPlant,
    stock: i32,
    range: u32,
}

struct Load {
    city: c6_core::CityId,
    center: c6_core::PlotId,
    demand: u16,
    supplied: u16,
    free: u16,
    industrialist: bool,
    project: bool,
}

impl Load {
    // Resources::ConvertAvailableResourceToPowerCity carries unused power to
    // the next destination. Only fresh conversions receive the governor bonus.
    fn serve(&mut self, output: u16, remaining: &mut i32, extra: &mut u16) {
        if self.project || self.demand == self.supplied {
            return;
        }
        let reused = (*extra).min(self.demand - self.supplied);
        *extra -= reused;
        self.supplied += reused;
        if self.demand == self.supplied || *remaining == 0 {
            return;
        }
        let missing = u32::from(self.demand - self.supplied);
        let rate = u32::from(output) + u32::from(self.industrialist);
        let units = missing.div_ceil(rate).min(*remaining as u32);
        *remaining -= units as i32;
        let generated = units * rate;
        self.supplied += generated.min(missing) as u16;
        *extra = generated.saturating_sub(missing) as u16;
    }
}

/// Green energy tourism counts all free power, including surplus from
/// cities without consumers. Regional fuel and project power are temporary.
pub fn free_power(
    rules: &CompiledRules,
    state: &crate::state::GameState,
    c: &crate::state::City,
) -> i32 {
    let city = c.id;
    let actor = c.owner;
    let Some(player) = state.players().get(actor) else {
        return 0;
    };
    let bonus = renewable_bonus(player, city);
    let renewable = c
        .territory
        .iter()
        .copied()
        .filter(|&p| state.board().city_owner(p) == Some(city))
        .map(|p| renewable_at(rules, state, c, p, bonus))
        .sum::<i32>();
    let local = renewable
        + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::City,
            c6_rules::Channel::CityPower,
            &crate::modifiers::EvalContext::for_city(actor, city),
        );
    local * (100 + free_power_bonus(rules, state, c)) / 100
}

/// CityHasSpecificGovernorPromotion retests the host on establishment
/// and removal, including immediate re-establishment at a retained post.
/// A change without an attached improvement or dam leaves demand pending.
pub(crate) fn posting_change<T>(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    change: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> T {
    use c6_rules::{
        Channel, GovernorPromotion::RenewableEnergy, ModifierSource, Predicate, TargetKind,
    };
    let host = |s: &crate::state::GameState| {
        let p = s.players().get(actor)?;
        let city = p.governor_assignments[RenewableEnergy.governor() as usize];
        if !p.has_established_promotion(city, RenewableEnergy) {
            return None;
        }
        let c = s.cities().get(city)?;
        let improvement = c.territory.iter().any(|&q| {
            s.board().city_owner(q) == Some(city)
                && s.board()
                    .improvement(q)
                    .is_some_and(|k| r.improvement(k).renewable_power > 0)
                && eligible_sources(s.board(), c, q) > 0
        });
        let building = || {
            r.modifiers
                .candidates(TargetKind::City, Channel::CityPower, None)
                .iter()
                .any(|m| {
                    matches!(m.source, ModifierSource::Building(_))
                        && m.def.predicate == Predicate::EstablishedPromotion(RenewableEnergy)
                        && crate::modifiers::active(
                            r,
                            s,
                            &crate::modifiers::EvalContext::for_city(actor, city),
                            m,
                        )
                })
        };
        (improvement || building()).then_some(city)
    };
    let before = host(w.state());
    let result = change(w);
    let after = host(w.state());
    if before != after {
        for id in [before, after].into_iter().flatten() {
            free_source_changed(r, w, id);
        }
    }
    result
}

fn eligible_sources(
    board: &crate::state::Board,
    c: &crate::state::City,
    q: c6_core::PlotId,
) -> i32 {
    let pending = c
        .pending_renewables
        .iter()
        .filter(|&&s| s == crate::state::governors::RenewableSource::Improvement(q))
        .count();
    board.improvement_power_sources(q) - pending as i32
}

fn renewable_bonus(player: &crate::state::Player, city: CityId) -> i32 {
    // Renewable Energy adds two units per producing improvement,
    // including a four-power Geothermal Plant.

    if player.has_established_promotion(city, c6_rules::GovernorPromotion::RenewableEnergy) {
        2
    } else {
        0
    }
}

fn renewable_at(
    rules: &CompiledRules,
    state: &crate::state::GameState,
    city: &crate::state::City,
    plot: c6_core::PlotId,
    bonus: i32,
) -> i32 {
    let b = state.board();
    let Some(k) = b.improvement(plot) else {
        return 0;
    };
    let power = rules.improvement(k).renewable_power;
    if power == 0 {
        return 0;
    }
    let base = i32::from(power) * b.improvement_power_sources(plot);
    if bonus == 0 {
        base
    } else {
        base + bonus * eligible_sources(b, city, plot)
    }
}

fn free_power_bonus(r: &CompiledRules, s: &crate::state::GameState, c: &crate::state::City) -> i32 {
    crate::modifiers::sum_i32(
        r,
        s,
        c6_rules::TargetKind::City,
        c6_rules::Channel::FreePowerPercent,
        &crate::modifiers::EvalContext::for_city(c.owner, c.id),
    )
    .max(0)
}

/// GetFreePowerAtPlot only exposes sources when free power is amplified.
/// City modifiers share the center. Building modifiers attach to the
/// building's district, while improvements keep their own coordinates.
pub fn free_power_at_plot(
    r: &CompiledRules,
    s: &crate::state::GameState,
    plot: c6_core::PlotId,
) -> i32 {
    use crate::modifiers::{self, EvalContext};
    use c6_rules::{Channel, ModifierSource, TargetKind};
    let Some(city) = s.board().city_owner(plot).and_then(|id| s.cities().get(id)) else {
        return 0;
    };
    let modifier = free_power_bonus(r, s, city);
    if modifier == 0 {
        return 0;
    }
    let local = if s.board().improvement(plot).is_some() {
        let Some(player) = s.players().get(city.owner) else {
            return 0;
        };
        renewable_at(r, s, city, plot, renewable_bonus(player, city.id))
    } else if plot == city.plot || s.board().district(plot).is_some() {
        let mut amount = 0;
        modifiers::scalar_contributions(
            r,
            s,
            TargetKind::City,
            Channel::CityPower,
            &EvalContext::for_city(city.owner, city.id),
            |m, n| {
                let location = match m.source {
                    ModifierSource::Building(k) => city.building_plot(k),
                    _ => Some(city.plot),
                };
                if location == Some(plot) {
                    amount += n;
                }
            },
        );
        amount
    } else {
        0
    };
    local * (100 + modifier) / 100
}

/// XP2 ChangeFreePower recalculates the city immediately. First power can
/// therefore be reported between dispatches, even with no buildings drawing
/// power. Leave the previous dispatch intact so temporary supply is preserved.
pub(crate) fn free_source_changed(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let first =
        !c.ever_generated_power && (c.temporary_power() > 0 || free_power(r, w.state(), c) > 0);
    if !c.pending_power_changes.is_empty() {
        w.edit_city(city, |c| c.refresh_power_demand(r));
    }
    if first {
        first_power(w, city);
    }
}

fn first_power(w: &mut WorldMut<'_>, city: c6_core::CityId) {
    let c = w.state().cities().get(city).unwrap();
    if !c.ever_generated_power {
        gossip::notify(w, Gossip::Power(city), c.owner, None);
        w.edit_city(city, |c| c.ever_generated_power = true);
    }
}

// A policy edit with no change in power is not a RecalculatePower
// signal. Only cities with pending consumers need a before/after check.
pub(crate) fn pending_supply(
    r: &CompiledRules,
    s: &crate::state::GameState,
    actor: PlayerId,
) -> Vec<(CityId, i32)> {
    s.players()
        .get(actor)
        .unwrap()
        .cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
        .filter(|c| !c.pending_power_changes.is_empty())
        .map(|c| (c.id, free_power(r, s, c)))
        .collect()
}

pub(crate) fn government_changed(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    before: &[(CityId, i32)],
) {
    let cities = w.state().players().get(actor).unwrap().cities.len();
    for i in 0..cities {
        let city = w.state().players().get(actor).unwrap().cities[i];
        if let Some((_, prior)) = before.iter().find(|(id, _)| *id == city)
            && *prior == free_power(r, w.state(), w.state().cities().get(city).unwrap())
        {
            continue;
        }
        free_source_changed(r, w, city);
    }
}

/// Temporary plant deliveries persist until the next dispatch. Renewables
/// and project power respond immediately to changes in the city.
pub(super) fn covers(
    r: &CompiledRules,
    s: &crate::state::GameState,
    c: &crate::state::City,
    demand: u16,
) -> bool {
    c.powered_by_project(r)
        || c.temporary_power() >= demand
        || s.players()
            .get(c.owner)
            .is_some_and(|p| p.kind != crate::state::PlayerKind::Major)
        || free_power(r, s, c) >= i32::from(demand - c.temporary_power())
}

pub(crate) fn fully_powered(
    r: &CompiledRules,
    s: &crate::state::GameState,
    c: &crate::state::City,
) -> bool {
    covers(r, s, c, c.required_power(r))
}

pub fn settle(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    military_upkeep(rules, world, actor);
    dispatch(rules, world, actor, None);
}

/// One delivery in XP2 conversion order. A zero fuel charge indicates
/// that this city received only the plant's unused generation.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Delivery {
    pub host: CityId,
    pub city: CityId,
    pub fuel: ResourceKind,
    pub units: i32,
    pub power: u16,
}

struct Dispatch {
    loads: Vec<Load>,
    /// Deliveries visible at the last ChangeResourceAmount callback.
    before_conversion: Option<usize>,
    deliveries: Vec<Delivery>,
}

fn evaluate(
    rules: &CompiledRules,
    state: &crate::state::GameState,
    player: &crate::state::Player,
    mut extraction: Option<[i32; 64]>,
) -> Dispatch {
    let actor = player.id;
    let held = super::stockpile::reserved(player);
    let mut plants = Vec::new();
    let mut loads = Vec::new();
    for city in player.cities_in_slot_order() {
        let c = state.cities().get(city).unwrap();
        let demand = c.required_power(rules);
        for i in c
            .buildings
            .iter_ones()
            .filter(|&i| !c.pillaged_buildings.contains(i))
        {
            let b = &rules.buildings[i];
            if let Some(plant) = &b.plant
                && let Some(site) =
                    super::construction::buildings::district(rules, state, c, b.kind)
            {
                let amount = player.strategic_amount(plant.fuel) - held[plant.fuel.index()];
                if amount > 0 {
                    plants.push(Station {
                        host: city,
                        plot: site.plot,
                        plant,
                        stock: amount,
                        range: plant.range + super::regional::extra_range(state, actor, site),
                    });
                }
            }
        }
        // Even a city without consumers can generate its first free power.
        let idle = demand == 0 && c.power_demand == 0;
        let free = free_power(rules, state, c);
        if idle && free <= 0 && c.free_power_at_dispatch == 0 {
            continue;
        }
        let local = free.clamp(0, i32::from(demand)) as u16;
        loads.push(Load {
            city,
            center: c.plot,
            demand,
            supplied: local,
            free: free.max(0) as u16,
            industrialist: player
                .has_established_promotion(city, c6_rules::GovernorPromotion::Industrialist),
            project: c.powered_by_project(rules),
        });
    }
    // The stable sort retains city order within a fuel. Standalone
    // settlement has no opening extraction counters and reads current
    // rates only when output and available quantities tie.
    plants.sort_by(|a, b| {
        b.plant
            .output_per_fuel
            .cmp(&a.plant.output_per_fuel)
            .then_with(|| b.stock.cmp(&a.stock))
            .then_with(|| {
                let (left, right) = (a.plant.fuel.index(), b.plant.fuel.index());
                if left == right {
                    return std::cmp::Ordering::Equal;
                }
                let gained = extraction
                    .get_or_insert_with(|| super::stockpile::extraction(rules, state, player));
                gained[right]
                    .cmp(&gained[left])
                    .then_with(|| right.cmp(&left))
            })
    });
    let mut spent = [0; 64];
    let mut deliveries = Vec::new();
    let mut before_conversion = None;
    for Station {
        host,
        plot,
        plant,
        range,
        stock,
    } in plants
    {
        let fuel = plant.fuel;
        let mut remaining = stock - spent[fuel.index()];
        let mut extra = 0;
        // An exporting station need not have a local consumer. Within
        // range only the owner's cities participate, irrespective of borders.
        let local = loads.iter().position(|l| l.city == host);
        for i in local
            .into_iter()
            .chain((0..loads.len()).filter(|&i| Some(i) != local))
        {
            let load = &mut loads[i];
            if load.city != host && state.board().geometry().distance(plot, load.center) > range {
                continue;
            }
            // XP2 spends the station's surplus first, then debits fuel
            // before supplying the new power. A later eligible city still
            // calls ChangeResourceAmount(0) if the fuel has run out.
            if !load.project && load.demand - load.supplied > extra {
                before_conversion = Some(deliveries.len());
            }
            let before = load.supplied;
            let stock_before = remaining;
            load.serve(plant.output_per_fuel, &mut remaining, &mut extra);
            if load.supplied > before {
                deliveries.push(Delivery {
                    host,
                    city: load.city,
                    fuel,
                    units: stock_before - remaining,
                    power: load.supplied - before,
                });
            }
        }
        spent[fuel.index()] = stock - remaining;
    }
    Dispatch {
        loads,
        deliveries,
        before_conversion,
    }
}

impl Load {
    fn apply(&self, c: &mut crate::state::City) {
        c.power_demand = self.demand;
        c.power_supplied = self.supplied;
        c.free_power_at_dispatch = self.free;
    }
}

pub(crate) fn dispatch(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    extraction: Option<[i32; 64]>,
) -> Vec<Delivery> {
    // Standalone settlement includes the city's power activation.
    // The turn engine calls dispatch_with_notices after finish_city.
    let count = world
        .state()
        .players()
        .get(actor)
        .map_or(0, |p| p.cities.len());
    for i in 0..count {
        let city = world.state().players().get(actor).unwrap().cities[i];
        if !world
            .state()
            .cities()
            .get(city)
            .unwrap()
            .pending_power_changes
            .is_empty()
        {
            world.edit_city(city, |c| c.refresh_power_demand(rules));
        }
    }
    dispatch_with_notices(rules, world, actor, extraction, |_| {})
}

pub(crate) fn dispatch_with_notices(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    extraction: Option<[i32; 64]>,
    mut notify: impl FnMut(crate::GameEvent),
) -> Vec<Delivery> {
    let Some(player) = world.state().players().get(actor) else {
        return Vec::new();
    };
    if player.kind != crate::state::PlayerKind::Major {
        return Vec::new();
    }
    let Dispatch {
        loads,
        deliveries,
        before_conversion,
    } = evaluate(rules, world.state(), player, extraction);
    if !player.power_fuel.is_empty() || !deliveries.is_empty() {
        let mut p = world.player_mut(actor).unwrap();
        p.power_fuel_mut().clear();
        for d in deliveries.iter().filter(|d| d.units > 0) {
            p.strategic_stock_mut()[d.fuel.index()] -= d.units;
            if let Some((_, n)) = p.power_fuel_mut().last_mut().filter(|(r, _)| *r == d.fuel) {
                *n += d.units;
            } else {
                p.power_fuel_mut().push((d.fuel, d.units));
            }
        }
    }
    // Each conversion replaces the entire distribution. Only the final
    // callback survives. Recreate that point after resetting temporary
    // power and crediting preceding deliveries. A partial surplus used by
    // the final consumer cannot turn on its powered entertainment yet.
    if let Some(end) = before_conversion {
        for load in &loads {
            let supplied = load.free.min(load.demand)
                + deliveries[..end]
                    .iter()
                    .filter(|d| d.city == load.city)
                    .map(|d| d.power)
                    .sum::<u16>();
            world.edit_city(load.city, |c| {
                c.free_power_at_dispatch = load.free;
                c.power_supplied = supplied;
            });
        }
        super::allocate_luxuries(rules, world, actor);
    }
    // RecalculatePower sees free sources before any fuel conversion.
    for load in &loads {
        if load.free > 0 {
            first_power(world, load.city);
        }
    }
    // ChangeTemporaryPower reports each recipient immediately. Preserve
    // delivery order for tied gossip reports, including surplus recipients.
    // Climate::ConsumeResource bills each fresh conversion separately.
    for (index, d) in deliveries.iter().enumerate() {
        if d.units > 0 {
            consume(rules, world, actor, d.fuel, d.units, Usage::Power);
        }
        first_power(world, d.city);
        if index == 0 {
            crate::progression::ages::record_with_rules(
                rules,
                world,
                actor,
                crate::progression::ages::Moment::First(crate::state::MomentKey::ResourcePower),
            );
        }
    }
    // SupplementCityPowerWithResources checks every recipient in slot
    // order after the last conversion. A project can cover the entire
    // shortfall without adding to the numerical supply.
    let turn = world.state().turn();
    for load in loads {
        world.edit_city(load.city, |c| {
            load.apply(c);
            if !load.project
                && load.supplied < load.demand
                && turn.saturating_sub(c.last_power_notice) >= 10
            {
                c.last_power_notice = turn;
                notify(crate::GameEvent::CityUnpowered {
                    owner: actor,
                    city: load.city,
                    required: load.demand,
                    supplied: load.supplied,
                });
            }
        });
    }
    deliveries
}
