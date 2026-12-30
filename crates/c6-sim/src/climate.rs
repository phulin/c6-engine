//! Gathering Storm resource accounting, deforestation and climate transitions.
pub(crate) mod coast;
use crate::WorldMut;
use crate::modifiers::Evaluation;
use crate::state::{
    PlayerKind,
    climate::{Climate, Consumption, Deforestation, Fuel},
};
use c6_core::{PlayerId, PlotId, ResourceKind};
use c6_rules::{Channel, CompiledRules, Feature, GameSpeed, TargetKind};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Usage {
    Unit,
    Power,
    Project,
    Route,
}

pub(crate) fn consume(
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    resource: ResourceKind,
    amount: i32,
    usage: Usage,
) {
    let rules = world.rules();
    let rate = rules.resource(resource).co2_per_resource;
    if rate <= 0
        || amount <= 0
        || !world
            .state()
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        return;
    }
    let mut raw = amount * 256;
    let mut weighted = raw;
    if usage == Usage::Unit {
        weighted /= 2;
        let reduction = Evaluation::for_player(rules, world.state(), owner)
            .sum_i32(TargetKind::Player, Channel::UnitCo2Reduction);
        if reduction > 0 {
            raw = raw * (100 - reduction) / 100;
            weighted = weighted * (100 - reduction) / 100;
        }
    }
    // Usage counters normalize each individual payment in Q8. The
    // player accounts below keep raw quantities until the footprint query.
    let emitted = world
        .state()
        .game_speed()
        .inverse_q8(weighted.saturating_mul(rate))
        / 256;
    {
        world.edit_climate(|climate| {
            let emissions = match usage {
                Usage::Power => &mut climate.power_emissions,
                Usage::Project => &mut climate.project_emissions,
                Usage::Unit => &mut climate.unit_emissions,
                Usage::Route => &mut climate.route_emissions,
            };
            *emissions += emitted;
            let fuels = &mut climate.account_mut(owner).fuels;
            let record = match fuels.iter().position(|f| f.resource == resource) {
                Some(i) => &mut fuels[i],
                None => {
                    fuels.push(Fuel {
                        resource,
                        total: Consumption::default(),
                        turn: Consumption::default(),
                    });
                    fuels.last_mut().unwrap()
                }
            };
            for counter in [&mut record.total, &mut record.turn] {
                counter.weighted_q8 += weighted;
                counter.raw_q8 += raw;
            }
        });
    };
}

pub(crate) fn reset_consumption(world: &mut WorldMut<'_>, owner: PlayerId) {
    if world
        .state()
        .climate()
        .account(owner)
        .is_some_and(|a| !a.fuels.is_empty())
    {
        {
            world.edit_climate(|c| {
                for f in &mut c.account_mut(owner).fuels {
                    f.turn = Consumption::default();
                }
            })
        };
    }
}

pub(crate) fn recapture(world: &mut WorldMut<'_>, owner: PlayerId, amount: i32, favor: i32) {
    if !world
        .state()
        .players()
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        return;
    }
    world.edit_climate(|climate| climate.account_mut(owner).captured += amount);
    {
        world.try_edit_player(owner, |player| {
            player.change_diplomatic_favor(favor);
        });
    }
}

fn deforestation(c: &mut Climate, turns: u32, observed: bool) {
    use Deforestation::*;
    if let Some(initial) = c.initial_removable.filter(|&n| n > 0) {
        let removed = if observed {
            c.removed_features - c.planted_woods
        } else {
            0
        };
        let percent = removed * 100 / initial;
        // Both data tables use strict upper bounds. No match retains the
        // prior category/modifier and contributes no new points.
        for (limit, level, points) in [
            (10, Light, -1),
            (25, Expected, 1),
            (40, Heavy, 3),
            (100, Extreme, 5),
        ] {
            if percent < limit {
                c.deforestation = Some(level);
                c.deforestation_points += points;
                break;
            }
        }
    }
    let average = c.deforestation_points as f32 / turns as f32;
    for (limit, modifier) in [(0., -20), (1., 0), (2., 10), (3., 30), (5., 50)] {
        if average < limit {
            c.modifier_percent = modifier;
            break;
        }
    }
}

fn forecast(c: &mut Climate, rules: &CompiledRules, speed: GameSpeed, change: i32) {
    let Some(size) = c.map_size else { return };
    let change = c.adjusted(i64::from(change));
    if change <= 0 {
        return;
    }
    let temp = c.temperature_change(rules, speed);
    let next = (c.level(rules, speed) + 1).max(i32::from(c.phase) + 2);
    let turns = |level: i32| {
        ((level as f32 * 0.5 - temp) * size.co2_per_degree() as f32) as i32 / change + 1
    };
    if next <= 8 {
        c.next_ice_loss_turns = Some(turns(next));
        // Phase I loses ice without flooding a coastal lowland.
        c.next_sea_rise_turns = Some(turns(next.max(3)));
    }
}

pub(crate) fn advance(world: &mut WorldMut<'_>) {
    warming(world);
    advance_events(world);
}

pub(crate) fn advance_events(world: &mut WorldMut<'_>) {
    let rules = world.rules();
    let turn = world.state().turn();
    let c = world.state().climate();
    let phase = c.phase;
    // Sea level replaces the weighted draw, but only after ongoing storms
    // have moved and applied their damage under the preceding climate phase.
    // RANDOM_EVENT_START_TURN = 2 counts from the selected opening.
    // The same gate applies to ongoing events and the forced sea-level roll.
    let enabled = world.state().elapsed_turns() >= 1;
    let forced =
        enabled && phase < 7 && c.level(rules, world.state().game_speed()) >= i32::from(phase) + 2;
    if enabled {
        crate::disasters::advance(world, forced);
    }
    if forced {
        let phase = phase + 1;
        coast::apply_with_events(world, phase);
        {
            world.edit_climate(|c| {
                c.phase = phase;
                c.disasters
                    .history
                    .push(crate::state::disasters::Occurrence::new(
                        turn,
                        c6_rules::disasters::Source::SeaLevel,
                        c6_rules::disasters::Severity::Phase(phase),
                        PlotId::NONE,
                    ));
            });
        };
    }
    // Plot damage, fertility and fallout change the yield of existing jobs.
    // City::TurnManager assigns citizens after loyalty, unless population,
    // construction or a border change has already triggered a new allocation.
    world.decay_fallout();
    // XP2 updates reactor age after event selection, even for pillaged plants.
    if !world.state().climate().disasters.reactors.is_empty() {
        {
            world.edit_climate(|c| {
                for reactor in &mut c.disasters.reactors {
                    reactor.age += 1;
                }
            })
        };
    }
}

pub(crate) fn warming(world: &mut WorldMut<'_>) {
    let rules = world.rules();
    let state = world.state();
    let climate = state.climate();
    if climate.initial_removable.is_none() {
        let board = state.board();
        let count = (0..board.plot_count())
            .filter(|&i| {
                matches!(
                    board.feature(PlotId::new(i as u32)),
                    Feature::Woods | Feature::Rainforest | Feature::Marsh
                )
            })
            .count();
        world.edit_climate(|climate| climate.initial_removable = Some(count as i32));
    }
    let state = world.state();
    if state.climate().accounts.is_empty() {
        return;
    }
    let turn = state.turn();
    let speed = state.game_speed();
    let mut majors = Vec::new();
    let mut observed = false;
    for (id, p) in state.players().iter().filter(|(_, p)| p.alive) {
        match p.kind {
            PlayerKind::Major => majors.push(id),
            PlayerKind::Barbarian => observed = true,
            _ => {}
        }
    }
    {
        world.edit_climate(|c| {
            let mut change = 0;
            c.worst_change = 0;
            for player in &majors {
                let a = c.account_mut(*player);
                a.previous = a.current;
                a.current = a.co2(rules, speed, false);
                let delta = a.current - a.previous;
                change += delta;
                c.worst_change = c.worst_change.max(delta);
            }
            c.average_change = change / (majors.len() as i32).max(1);
            if c.first_consumption.is_none() && c.accounts.iter().any(|a| !a.fuels.is_empty()) {
                c.first_consumption = turn.checked_sub(1);
            }
            if let Some(first) = c.first_consumption {
                deforestation(c, turn - first, observed);
                forecast(c, rules, speed, change);
            }
        })
    };
}

#[cfg(test)]
mod tests;
