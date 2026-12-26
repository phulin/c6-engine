//! Pay military upkeep before dispatching regional power plants. A plant's
//! leftover generation can supply other eligible cities during this activation.
use c6_core::{BitMask64, PlayerId};
use c6_rules::CompiledRules;
use c6_state::WorldMut;

pub fn settle(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(player) = world.state().players().get(actor) else {
        return;
    };
    let held = super::stockpile::reserved(rules, world.state(), player);
    let mut demand = [0i32; 64];
    for &id in &player.units {
        let Some(unit) = world.state().units().get(id) else {
            continue;
        };
        let def = rules.unit(unit.kind);
        if let Some(res) = def.prereq_resource
            && def.resource_upkeep > 0
        {
            demand[res.index()] += def.resource_upkeep as i32;
        }
    }
    let mut player = world.player_mut(actor).unwrap();
    let mut shortages = BitMask64::EMPTY;
    for (i, (stock, needed)) in player.strategic_stock.iter_mut().zip(demand).enumerate() {
        if *stock - held[i] < needed {
            shortages.insert(i);
        }
        *stock -= needed.min((*stock - held[i]).max(0));
    }
    player.shortages = shortages;
    drop(player);
    let mut plants = Vec::new();
    let mut loads = Vec::new();
    for &city in &world.state().players().get(actor).unwrap().cities {
        let c = world.state().cities().get(city).unwrap();
        let mut load = c
            .terrestrial_lasers
            .saturating_mul(c6_rules::SpaceProject::LASER_POWER);
        for i in c
            .buildings
            .iter_ones()
            .filter(|&i| !c.pillaged_buildings.contains(i))
        {
            let b = &rules.buildings[i];
            load = load.saturating_add(b.power_demand);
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
            loads.push((city, c.plot, load, local));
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
        for &mut (_, center, load, ref mut supplied) in &mut loads {
            if remaining == 0 {
                break;
            }
            if world.state().board().geometry().distance(plot, center) <= plant.range {
                let sent = remaining.min((load - *supplied) as i32);
                *supplied += sent as u16;
                remaining -= sent;
            }
        }
        world.player_mut(actor).unwrap().strategic_stock[plant.fuel.index()] =
            held + remaining / plant.output_per_fuel as i32;
    }
    for (city, _, demand, supplied) in loads {
        world.edit_city(city, |c| {
            c.power_demand = demand;
            c.power_supplied = supplied;
        });
    }
}
