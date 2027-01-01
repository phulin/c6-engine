//! Pay military upkeep before dispatching regional power plants. A plant's
//! leftover generation can supply other eligible cities during this activation.
use crate::WorldMut;
use crate::climate::{Usage, consume};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{CityId, PlayerId};

mod harbors;
pub(crate) use harbors::{Cardiff, building_power, update_building_power};

// XP2 Units::DoTurnActivate truncates to a whole percentage before
// converting it to Q8 and scaling by UNIT_MAX_STR_REDUCTION_INSUFFICIENT_RESOURCES.
pub(crate) fn military_upkeep(world: &mut WorldMut<'_>, actor: PlayerId) {
    let rules = world.rules();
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
    let requested = demand;
    let Some((paid_penalties, short)) =
        world.settle_unit_upkeep(actor, requested, held, &mut demand, pay)
    else {
        return;
    };
    let penalties = paid_penalties;
    needs_update |= short;
    if !pay {
        return;
    }
    for (i, paid) in demand.into_iter().enumerate() {
        if paid > 0 {
            consume(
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
        super::allocate_luxuries(world, actor);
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
            world.set_unit_fuel_penalty(unit.id, penalty);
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

/// Green energy tourism counts all free power, including surplus from
/// cities without consumers. Regional fuel and project power are temporary.
pub fn free_power(state: &crate::state::GameState, c: &crate::state::City) -> i32 {
    let city = c.id;
    let actor = c.owner;
    let Some(player) = state.players().get(actor) else {
        return 0;
    };
    let bonus = renewable_bonus(player, city);
    // Power reaches improvements outside the working rings. Pillage,
    // annexation and pending governor grants still affect their output.
    let renewable = state.derived().renewable_sites[city.index()]
        .iter()
        .copied()
        .map(|p| renewable_at(state, c, p, bonus))
        .sum::<i32>();
    let local = renewable
        + crate::modifiers::Evaluation::for_city(state, city)
            .sum_i32(c6_rules::TargetKind::City, c6_rules::Channel::CityPower);
    local * (100 + free_power_bonus(state, c)) / 100
}

/// CityHasSpecificGovernorPromotion retests the host on establishment
/// and removal, including immediate re-establishment at a retained post.
/// A change without an attached improvement or dam leaves demand pending.
pub(crate) fn renewable_host(w: &WorldMut<'_>, actor: PlayerId) -> Option<CityId> {
    let r = w.rules();
    let s = w.state();
    use c6_rules::{
        Channel, GovernorPromotion::RenewableEnergy, ModifierSource, Predicate, TargetKind,
    };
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
            .slice(TargetKind::City, Channel::CityPower)
            .iter()
            .any(|m| {
                matches!(m.source, ModifierSource::Building(_))
                    && m.def.predicate == Predicate::EstablishedPromotion(RenewableEnergy)
                    && crate::modifiers::Evaluation::for_city(s, city).active(m)
            })
    };
    (improvement || building()).then_some(city)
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
    state: &crate::state::GameState,
    city: &crate::state::City,
    plot: c6_core::PlotId,
    bonus: i32,
) -> i32 {
    let rules = state.rules();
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

fn free_power_bonus(s: &crate::state::GameState, c: &crate::state::City) -> i32 {
    crate::modifiers::Evaluation::for_city(s, c.id)
        .sum_i32(
            c6_rules::TargetKind::City,
            c6_rules::Channel::FreePowerPercent,
        )
        .max(0)
}

/// GetFreePowerAtPlot only exposes sources when free power is amplified.
/// City modifiers share the center. Building modifiers attach to the
/// building's district, while improvements keep their own coordinates.
pub fn free_power_at_plot(s: &crate::state::GameState, plot: c6_core::PlotId) -> i32 {
    use crate::modifiers::Evaluation;
    use c6_rules::{Channel, ModifierSource, TargetKind};
    let Some(city) = s.board().city_owner(plot).and_then(|id| s.cities().get(id)) else {
        return 0;
    };
    let modifier = free_power_bonus(s, city);
    if modifier == 0 {
        return 0;
    }
    let local = if s.board().improvement(plot).is_some() {
        let Some(player) = s.players().get(city.owner) else {
            return 0;
        };
        renewable_at(s, city, plot, renewable_bonus(player, city.id))
    } else if plot == city.plot || s.board().district(plot).is_some() {
        let mut amount = 0;
        Evaluation::for_city(s, city.id).scalar_contributions(
            TargetKind::City,
            Channel::CityPower,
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
pub(crate) fn free_source_changed(w: &mut WorldMut<'_>, city: CityId) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let first =
        !c.ever_generated_power && (c.temporary_power() > 0 || free_power(w.state(), c) > 0);
    if !c.pending_power_changes.is_empty() {
        w.set_city_power_demand(city);
    }
    if first {
        first_power(w, city);
    }
}

fn first_power(w: &mut WorldMut<'_>, city: c6_core::CityId) {
    let c = w.state().cities().get(city).unwrap();
    if !c.ever_generated_power {
        gossip::notify(w, Gossip::Power(city), c.owner, None);
        w.set_city_ever_generated_power(city, true);
    }
}

// A policy edit with no change in power is not a RecalculatePower
// signal. Only cities with pending consumers need a before/after check.
pub(crate) fn pending_supply(s: &crate::state::GameState, actor: PlayerId) -> Vec<(CityId, i32)> {
    s.players()
        .get(actor)
        .unwrap()
        .cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
        .filter(|c| !c.pending_power_changes.is_empty())
        .map(|c| (c.id, free_power(s, c)))
        .collect()
}

pub(crate) fn government_changed(w: &mut WorldMut<'_>, actor: PlayerId, before: &[(CityId, i32)]) {
    let cities = w.state().players().get(actor).unwrap().cities.len();
    for i in 0..cities {
        let city = w.state().players().get(actor).unwrap().cities[i];
        if let Some((_, prior)) = before.iter().find(|(id, _)| *id == city)
            && *prior == free_power(w.state(), w.state().cities().get(city).unwrap())
        {
            continue;
        }
        free_source_changed(w, city);
    }
}

/// Temporary plant deliveries persist until the next dispatch. Renewables
/// and project power respond immediately to changes in the city.
pub(super) fn covers(s: &crate::state::GameState, c: &crate::state::City, demand: u16) -> bool {
    let r = s.rules();
    c.powered_by_project(r)
        || c.temporary_power() >= demand
        || s.players()
            .get(c.owner)
            .is_some_and(|p| p.kind != crate::state::PlayerKind::Major)
        || free_power(s, c) >= i32::from(demand - c.temporary_power())
}

pub(crate) fn fully_powered(s: &crate::state::GameState, c: &crate::state::City) -> bool {
    let r = s.rules();
    covers(s, c, c.required_power(r))
}

pub fn settle(world: &mut WorldMut<'_>, actor: PlayerId) {
    military_upkeep(world, actor);
    refresh_demand(world, actor);
    dispatch(world, actor, None);
}

pub(crate) fn refresh_demand(world: &mut WorldMut<'_>, actor: PlayerId) {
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
            world.set_city_power_demand(city);
        }
    }
}

pub(crate) fn dispatch(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    mut extraction: Option<[i32; 64]>,
) {
    let state = world.state();
    let Some(player) = state.players().get(actor) else {
        return;
    };
    if player.kind != crate::state::PlayerKind::Major {
        return;
    }
    let rules = state.rules();
    let held = super::stockpile::reserved(player);
    let mut plants = Vec::new();
    let cities: Vec<_> = player.cities_in_slot_order().collect();
    for &city in &cities {
        let c = state.cities().get(city).unwrap();
        for i in c
            .buildings
            .iter_ones()
            .filter(|&i| !c.pillaged_buildings.contains(i))
        {
            let b = &rules.buildings[i];
            if let Some(plant) = &b.plant
                && let Some(site) = super::construction::buildings::district(state, c, b.kind)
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
                let gained =
                    extraction.get_or_insert_with(|| super::stockpile::extraction(state, player));
                gained[right]
                    .cmp(&gained[left])
                    .then_with(|| right.cmp(&left))
            })
    });
    if !player.power_fuel.is_empty() {
        world.clear_power_fuel(actor);
    }
    for &city in &cities {
        let c = world.state().cities().get(city).unwrap();
        let demand = c.required_power(rules);
        let free = free_power(world.state(), c).max(0) as u16;
        world.reset_city_power(city, demand, free);
        if free > 0 {
            first_power(world, city);
        }
    }

    for Station {
        host,
        plot,
        plant,
        range,
        ..
    } in plants
    {
        let fuel = plant.fuel;
        let mut extra = 0u16;
        // The host draws first, then the other cities in slot order.
        for city in std::iter::once(host).chain(cities.iter().copied().filter(|&id| id != host)) {
            let c = world.state().cities().get(city).unwrap();
            let mut missing = c.power_demand - c.power_supplied;
            if missing == 0
                || c.powered_by_project(rules)
                || (city != host && world.state().board().geometry().distance(plot, c.plot) > range)
            {
                continue;
            }
            // Surplus reaches this city before ChangeResourceAmount redistributes
            // luxuries, even when it covers only part of the demand.
            if extra > 0 {
                let reused = extra.min(missing);
                extra -= reused;
                missing -= reused;
                world.set_city_power_supplied(city, c.power_supplied + reused);
                first_power(world, city);
                if missing == 0 {
                    continue;
                }
            }
            let player = world.state().players().get(actor).unwrap();
            let first = player.power_fuel.is_empty();
            let bonus =
                player.has_established_promotion(city, c6_rules::GovernorPromotion::Industrialist);
            let rate = u32::from(plant.output_per_fuel) + u32::from(bonus);
            let available = player.strategic_amount(fuel) - held[fuel.index()];
            let units = (u32::from(missing).div_ceil(rate) as i32).min(available);
            if units > 0 {
                world.spend_power_fuel(actor, fuel, units);
            }
            // Even a zero debit triggers distribution when the fuel ran out.
            super::allocate_luxuries(world, actor);
            if units <= 0 {
                continue;
            }
            consume(world, actor, fuel, units, Usage::Power);
            let generated = units as u32 * rate;
            let supplied = generated.min(u32::from(missing));
            extra = (generated - supplied) as u16;
            let c = world.state().cities().get(city).unwrap();
            world.set_city_power_supplied(city, c.power_supplied + supplied as u16);
            first_power(world, city);
            if first {
                crate::progression::ages::record(
                    world,
                    actor,
                    crate::progression::ages::Moment::First(crate::state::MomentKey::ResourcePower),
                );
            }
        }
    }
}
