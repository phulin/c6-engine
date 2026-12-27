//! Pay military upkeep before dispatching regional power plants. A plant's
//! leftover generation can supply other eligible cities during this activation.
use crate::climate::{Usage, consume};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{BitMask64, PlayerId};
use c6_rules::CompiledRules;
use c6_state::WorldMut;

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
    if player.kind != c6_state::PlayerKind::Major {
        return;
    }
    let held = super::stockpile::reserved(player);
    let count = player.units.len();
    let mut needs_update = false;
    let mut demand = [0i32; 64];
    for &id in &player.units {
        let Some(unit) = world.state().units().get(id) else {
            continue;
        };
        needs_update |= unit.fuel_penalty > 0;
        let def = rules.unit(unit.kind);
        if let Some(res) = def.prereq_resource
            && def.resource_upkeep > 0
            && !world.state().unit_grants(id).ignore_resource_maintenance
        {
            demand[res.index()] += def.resource_upkeep as i32;
        }
    }
    let mut penalties = [0i32; 64];
    let requested = demand;
    {
        let Some(mut player) = world.player_mut(actor) else {
            return;
        };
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
pub fn free_power(rules: &CompiledRules, state: &c6_state::GameState, c: &c6_state::City) -> i32 {
    let city = c.id;
    let actor = c.owner;
    let Some(player) = state.players().get(actor) else {
        return 0;
    };
    let board = state.board();
    // Renewable Energy adds two units per producing improvement,
    // including a four-power Geothermal Plant.
    let bonus =
        if player.has_established_promotion(city, c6_rules::GovernorPromotion::RenewableEnergy) {
            2
        } else {
            0
        };
    let renewable = c
        .territory
        .iter()
        .copied()
        .filter(|&p| board.city_owner(p) == Some(city) && !board.is_improvement_pillaged(p))
        .filter_map(|p| board.improvement(p))
        .map(|k| i32::from(rules.improvement(k).renewable_power))
        .filter(|&power| power > 0)
        .map(|power| power + bonus)
        .sum::<i32>();
    let local = renewable
        + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::City,
            c6_rules::Channel::CityPower,
            &crate::modifiers::EvalContext::for_city(actor, city),
        );
    let modifier = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::City,
        c6_rules::Channel::FreePowerPercent,
        &crate::modifiers::EvalContext::for_city(actor, city),
    );
    local * (100 + modifier.max(0)) / 100
}

/// Temporary plant deliveries persist until the next dispatch. Renewables
/// and project power respond immediately to changes in the city.
pub(super) fn covers(
    r: &CompiledRules,
    s: &c6_state::GameState,
    c: &c6_state::City,
    demand: u16,
) -> bool {
    c.powered_by_project(r)
        || c.temporary_power() >= demand
        || s.players()
            .get(c.owner)
            .is_some_and(|p| p.kind != c6_state::PlayerKind::Major)
        || free_power(r, s, c) >= i32::from(demand - c.temporary_power())
}

pub(crate) fn fully_powered(
    r: &CompiledRules,
    s: &c6_state::GameState,
    c: &c6_state::City,
) -> bool {
    covers(r, s, c, c.required_power(r))
}

pub fn settle(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    military_upkeep(rules, world, actor);
    dispatch(rules, world, actor);
}

pub(crate) fn dispatch(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(player) = world.state().players().get(actor) else {
        return;
    };
    if player.kind != c6_state::PlayerKind::Major {
        return;
    }
    let held = super::stockpile::reserved(player);
    let clear_demand = !player.power_fuel.is_empty();
    if clear_demand && let Some(mut p) = world.player_mut(actor) {
        p.power_fuel_mut().clear();
    }
    let state = world.state();
    let player = state.players().get(actor).unwrap();
    let mut plants = Vec::new();
    let mut loads = Vec::new();
    for &city in &player.cities {
        let c = state.cities().get(city).unwrap();
        let demand = c.required_power(rules);
        for i in c
            .buildings
            .iter_ones()
            .filter(|&i| !c.pillaged_buildings.contains(i))
        {
            let b = &rules.buildings[i];
            if let Some(plant) = &b.plant
                && let Some(site) = c
                    .districts
                    .iter()
                    .filter_map(|&id| state.districts().get(id))
                    .find(|d| {
                        d.completed
                            && (d.kind == b.district
                                || rules.district(d.kind).replaces == Some(b.district))
                    })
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
    // XP2 sorts fuel types, then iterates plants in city order. Retrieve map
    // extraction only when equal-output fuels also tie in available stock.
    let mut extraction = None;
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
    let mut generated = false;
    for Station {
        host: city,
        plot,
        plant,
        range,
        ..
    } in plants
    {
        let available = world
            .state()
            .players()
            .get(actor)
            .unwrap()
            .strategic_amount(plant.fuel)
            - held[plant.fuel.index()];
        if available <= 0 {
            continue;
        }
        let mut remaining = available;
        let mut extra = 0;
        if let Some(local) = loads.iter_mut().find(|l| l.city == city) {
            local.serve(plant.output_per_fuel, &mut remaining, &mut extra);
        }
        for nearby in &mut loads {
            if remaining == 0 && extra == 0 {
                break;
            }
            if nearby.city != city
                && world
                    .state()
                    .board()
                    .geometry()
                    .distance(plot, nearby.center)
                    <= range
            {
                nearby.serve(plant.output_per_fuel, &mut remaining, &mut extra);
            }
        }
        let used = available - remaining;
        if used > 0 {
            let mut p = world.player_mut(actor).unwrap();
            p.strategic_stock_mut()[plant.fuel.index()] -= used;
            if let Some((_, n)) = p
                .power_fuel_mut()
                .iter_mut()
                .find(|(r, _)| *r == plant.fuel)
            {
                *n += used;
            } else {
                p.power_fuel_mut().push((plant.fuel, used));
            }
            generated = true;
            consume(rules, world, actor, plant.fuel, used, Usage::Power);
        }
    }
    if generated {
        crate::progression::ages::record_with_rules(
            rules,
            world,
            actor,
            crate::progression::ages::Moment::First(c6_state::MomentKey::ResourcePower),
        );
    }
    for load in loads {
        let first = (load.free > 0 || load.supplied > 0)
            && !world
                .state()
                .cities()
                .get(load.city)
                .unwrap()
                .ever_generated_power;
        if first {
            gossip::notify(world, Gossip::Power(load.city), actor, None);
        }
        world.edit_city(load.city, |c| {
            c.ever_generated_power |= first;
            c.power_demand = load.demand;
            c.power_supplied = load.supplied;
            c.free_power_at_dispatch = load.free;
        });
    }
}
