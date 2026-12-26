//! Pay military upkeep before dispatching regional power plants. A plant's
//! leftover generation can supply other eligible cities during this activation.
use crate::climate::{Usage, consume};
use c6_core::{BitMask64, PlayerId};
use c6_rules::CompiledRules;
use c6_state::WorldMut;

// XP2 Units::DoTurnActivate truncates to a whole percentage before
// converting it to Q8 and scaling by UNIT_MAX_STR_REDUCTION_INSUFFICIENT_RESOURCES.
fn reduction(deficit: i32, demand: i32) -> u8 {
    let percent = i64::from(deficit) * 100 / i64::from(demand);
    ((percent * 256 / 100) * 20 / 256) as u8
}

fn military_upkeep(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    held: &[i32; 64],
) {
    let Some(player) = world.state().players().get(actor) else {
        return;
    };
    if player.kind != c6_state::PlayerKind::Major {
        return;
    }
    let count = player.units.len();
    let mut needs_update = false;
    let mut demand = [0i32; 64];
    for &id in &player.units {
        let Some(unit) = world.state().units().get(id) else {
            continue;
        };
        needs_update |= unit.fuel_penalty != 0;
        let def = rules.unit(unit.kind);
        if let Some(res) = def.prereq_resource
            && def.resource_upkeep > 0
        {
            demand[res.index()] += def.resource_upkeep as i32;
        }
    }
    let mut penalties = [0u8; 64];
    {
        let Some(mut player) = world.player_mut(actor) else {
            return;
        };
        let mut shortages = BitMask64::EMPTY;
        for (i, (stock, needed)) in player.strategic_stock.iter_mut().zip(demand).enumerate() {
            if needed == 0 {
                continue;
            }
            let paid = needed.min((*stock - held[i]).max(0));
            *stock -= paid;
            demand[i] = paid;
            if paid < needed {
                shortages.insert(i);
                penalties[i] = reduction(needed - paid, needed);
                needs_update = true;
            }
        }
        player.shortages = shortages;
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
            .filter(|_| def.resource_upkeep > 0)
            .map_or(0, |k| penalties[k.index()]);
        if penalty != unit.fuel_penalty {
            world.edit_unit(unit.id, |u| u.fuel_penalty = penalty);
        }
    }
}

pub fn settle(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(player) = world.state().players().get(actor) else {
        return;
    };
    let held = super::stockpile::reserved(rules, world.state(), player);
    let clear_demand = !player.power_fuel.is_empty();
    military_upkeep(rules, world, actor, &held);
    if clear_demand && let Some(mut p) = world.player_mut(actor) {
        p.power_fuel.clear();
    }
    let mut plants = Vec::new();
    let mut loads = Vec::new();
    for &city in &world.state().players().get(actor).unwrap().cities {
        let c = world.state().cities().get(city).unwrap();
        let load = c.required_power(rules);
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
                    .filter_map(|&id| world.state().districts().get(id))
                    .find(|d| d.kind == b.district && d.completed && !d.pillaged)
            {
                plants.push((site.plot, plant));
            }
        }
        if load > 0 || c.power_demand > 0 {
            let local = crate::modifiers::sum_i32(
                rules,
                world.state(),
                c6_rules::TargetKind::City,
                c6_rules::Channel::CityPower,
                &crate::modifiers::EvalContext::for_city(actor, city),
            )
            .clamp(0, i32::from(load)) as u16;
            // Logistics bypasses fuel dispatch. Keep actual supply separate
            // so changing the active order removes the benefit immediately.
            loads.push((city, c.plot, load, local, c.powered_by_project(rules)));
        }
    }
    // Prefer the most fuel-efficient plant, then the stable plot order.
    plants.sort_unstable_by_key(|(p, plant)| (std::cmp::Reverse(plant.output_per_fuel), *p));
    for (plot, plant) in plants {
        let available = world
            .state()
            .players()
            .get(actor)
            .unwrap()
            .strategic_amount(plant.fuel);
        let held = held[plant.fuel.index()].min(available);
        let mut remaining = (available - held) * plant.output_per_fuel as i32;
        for &mut (_, center, load, ref mut supplied, by_project) in &mut loads {
            if by_project {
                continue;
            }
            if remaining == 0 {
                break;
            }
            if world.state().board().geometry().distance(plot, center) <= plant.range {
                let sent = remaining.min((load - *supplied) as i32);
                *supplied += sent as u16;
                remaining -= sent;
            }
        }
        let left = held + remaining / plant.output_per_fuel as i32;
        if left < available {
            let mut p = world.player_mut(actor).unwrap();
            p.strategic_stock[plant.fuel.index()] = left;
            if let Some((_, n)) = p.power_fuel.iter_mut().find(|(r, _)| *r == plant.fuel) {
                *n += available - left;
            } else {
                p.power_fuel.push((plant.fuel, available - left));
            }
            drop(p);
            consume(
                rules,
                world,
                actor,
                plant.fuel,
                available - left,
                Usage::Power,
            );
        }
    }
    for (city, _, demand, supplied, _) in loads {
        world.edit_city(city, |c| {
            c.power_demand = demand;
            c.power_supplied = supplied;
        });
    }
}
