//! Great Work creation, display, theming and transfers.
use c6_core::{MovementPoints, PlayerId, UnitId, Yields};
use c6_rules::{CompiledRules, WorkKind};
use c6_state::{
    City, GameState, WorldMut,
    works::{Slot, Work},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Create { creator: UnitId, slot: Slot },
    Move { from: Slot, to: Slot },
}

pub fn output(city: &City) -> (Yields, i32) {
    output_with_theme(city, 0, |_| false)
}

pub fn owner_output(rules: &CompiledRules, state: &GameState, city: &City) -> (Yields, i32) {
    if city.works.is_empty() {
        return (Yields::ZERO, 0);
    }
    let auto = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::AutomaticTheme,
        &crate::modifiers::EvalContext::for_player(city.owner),
    ) > 0;
    let relic = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::City,
        c6_rules::Channel::RelicPercent,
        &crate::modifiers::EvalContext::for_city(city.owner, city.id),
    );
    output_with_theme(city, relic, |building| {
        let slots = rules.building(building).work_slots as usize;
        auto && slots >= 3
            && city
                .works
                .iter()
                .filter(|w| w.slot.building == building)
                .count()
                == slots
    })
}

fn output_with_theme(
    city: &City,
    relic: i32,
    themed: impl Fn(c6_core::BuildingKind) -> bool,
) -> (Yields, i32) {
    let mut yields = Yields::ZERO;
    let mut tourism = 0;
    for work in &city.works {
        if !city.has_operating_building(work.slot.building) {
            continue;
        }
        let (mut y, mut t) = work.kind.yield_and_tourism();
        if work.kind == WorkKind::Relic {
            y = y.scale_percent(relic);
            t = t * (100 + relic) / 100;
        }
        if themed(work.slot.building) {
            y += y;
            t *= 2;
        } else if work.kind == WorkKind::Art {
            let mut creators = [UnitId::NONE; 3];
            let mut count = 0;
            for w in city
                .works
                .iter()
                .filter(|other| other.slot.building == work.slot.building)
            {
                if count < 3 && !creators.contains(&w.creator) {
                    creators[count] = w.creator;
                    count += 1;
                }
            }
            if count == 3 {
                y += y;
                t *= 2;
            } else if city.works.iter().any(|w| {
                w.slot.building == work.slot.building
                    && w.creator == work.creator
                    && w.slot.index < work.slot.index
            }) {
                y.culture = 100;
                t = 1;
            }
        }
        yields += y;
        tourism += t;
    }
    (yields, tourism)
}

pub fn compatible(rules: &CompiledRules, city: &City, slot: Slot, kind: WorkKind) -> bool {
    rules.buildings.get(slot.building.index()).is_some_and(|b| {
        slot.city == city.id
            && city.has_operating_building(slot.building)
            && slot.index < b.work_slots
            && b.work_type.is_none_or(|k| k == kind)
    })
}

fn at(state: &GameState, slot: Slot) -> Option<Work> {
    state
        .cities()
        .get(slot.city)?
        .works
        .iter()
        .find(|w| w.slot == slot)
        .copied()
}

pub fn validate(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<(), &'static str> {
    let owned = |slot: Slot| {
        state
            .cities()
            .get(slot.city)
            .filter(|c| c.owner == actor)
            .ok_or("unavailable collection")
    };
    match order {
        Order::Create { creator, slot } => {
            let city = owned(slot)?;
            let u = state
                .units()
                .get(creator)
                .filter(|u| u.owner == actor && !u.movement.is_zero() && u.charges > 0)
                .ok_or("creator unavailable")?;
            let kind = rules.unit(u.kind).creates_work.ok_or("not a creator")?;
            if !compatible(rules, city, slot, kind) || at(state, slot).is_some() {
                return Err("missing or occupied slot");
            }
            let district = rules.building(slot.building).district;
            if !city.districts.iter().any(|&id| {
                state.districts().get(id).is_some_and(|d| {
                    d.plot == u.plot && d.kind == district && d.completed && !d.pillaged
                })
            }) {
                return Err("creator must be at the venue");
            }
        }
        Order::Move { from, to } => {
            let source = owned(from)?;
            let dest = owned(to)?;
            let work = at(state, from).ok_or("no work here")?;
            if from == to
                || work.movable_on > state.turn()
                || !compatible(rules, dest, to, work.kind)
            {
                return Err("cannot move this work");
            }
            if at(state, to).is_some_and(|w| {
                w.movable_on > state.turn() || !compatible(rules, source, from, w.kind)
            }) {
                return Err("cannot swap these works");
            }
        }
    }
    Ok(())
}

pub(crate) fn apply(rules: &CompiledRules, world: &mut WorldMut<'_>, order: Order) {
    let movable_on = world.state().turn() + 10;
    match order {
        Order::Create { creator, slot } => {
            let u = *world.state().units().get(creator).unwrap();
            let kind = rules.unit(u.kind).creates_work.unwrap();
            world.edit_works(slot.city, |works| {
                works.push(Work {
                    kind,
                    creator,
                    slot,
                    movable_on,
                })
            });
            if u.charges == 1 {
                world.remove_unit(creator);
            } else {
                world.edit_unit(creator, |u| {
                    u.charges -= 1;
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
            }
        }
        Order::Move { from, to } => {
            let a = at(world.state(), from).unwrap();
            let b = at(world.state(), to);
            world.edit_works(from.city, |v| v.retain(|w| w.slot != from));
            world.edit_works(to.city, |v| {
                v.retain(|w| w.slot != to);
                v.push(Work {
                    slot: to,
                    movable_on,
                    ..a
                });
            });
            if let Some(b) = b {
                world.edit_works(from.city, |v| {
                    v.push(Work {
                        slot: from,
                        movable_on,
                        ..b
                    })
                });
            }
        }
    }
}

/// Place a relic in an empty compatible venue. Never evict a displayed work.
pub(crate) fn relic(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    creator: UnitId,
) {
    let state = world.state();
    let slot = state
        .players()
        .get(owner)
        .unwrap()
        .cities
        .iter()
        .find_map(|&city| {
            let c = state.cities().get(city)?;
            c.buildings.iter_ones().find_map(|i| {
                let b = &rules.buildings[i];
                (0..b.work_slots)
                    .map(|index| Slot {
                        city,
                        building: b.kind,
                        index,
                    })
                    .find(|&s| compatible(rules, c, s, WorkKind::Relic) && at(state, s).is_none())
            })
        });
    if let Some(slot) = slot {
        let movable_on = state.turn().saturating_add(10);
        world.edit_works(slot.city, |works| {
            works.push(Work {
                kind: WorkKind::Relic,
                creator,
                slot,
                movable_on,
            })
        });
    }
}

pub(crate) fn relic_tourism(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> i32 {
    let mut total = 0;
    for &id in &state.players().get(actor).unwrap().cities {
        let Some(city) = state.cities().get(id) else {
            continue;
        };
        let count = city
            .works
            .iter()
            .filter(|w| w.kind == WorkKind::Relic && city.has_operating_building(w.slot.building))
            .count();
        if count > 0 {
            let pct = crate::modifiers::sum_i32(
                rules,
                state,
                c6_rules::TargetKind::City,
                c6_rules::Channel::RelicPercent,
                &crate::modifiers::EvalContext::for_city(actor, id),
            );
            total += count as i32 * WorkKind::Relic.yield_and_tourism().1 * (100 + pct) / 100;
        }
    }
    total
}
