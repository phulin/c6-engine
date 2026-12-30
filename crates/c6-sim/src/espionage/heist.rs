//! A heist checks the target's buildings in definition order, then slot
//! order. The victim's works vector can be in any order after swaps.
use super::{CompiledRules, GameState, Mission, PlayerId, PlayerKind, Station, WorldMut, district};
use crate::progression::works::{inspire_if_themed, slots, vacancy};
use crate::state::works::{Slot, Work};

pub(super) fn target(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    station: Station,
) -> Option<(Work, Slot)> {
    if state.players().get(station.owner)?.kind == PlayerKind::CityState {
        return None;
    }
    let id = district(rules, state, station.city, Mission::GreatWorkHeist)?;
    let site = state.districts().get(id)?;
    let theater = site.kind;
    let player = state.players().get(actor)?;
    let city = state.cities().get(station.city)?;
    let mut buildings = city
        .buildings
        .iter_ones()
        .map(|i| &rules.buildings[i])
        .filter(|b| slots(rules, city, b.kind) > 0)
        .collect::<Vec<_>>();
    buildings.sort_unstable_by_key(|b| b.collection_index);
    for building in buildings {
        if !city.building_plot(building.kind).map_or_else(
            || {
                building.district == theater
                    || rules.district(theater).replaces == Some(building.district)
            },
            |plot| plot == site.plot,
        ) {
            continue;
        }
        for index in 0..slots(rules, city, building.kind) {
            let Some(&work) = city.works.iter().find(|w| {
                w.slot.venue == crate::state::works::Venue::Building(building.kind)
                    && w.slot.index == index
            }) else {
                continue;
            };
            if let Some(slot) = player
                .cities_in_slot_order()
                .find_map(|id| vacancy(rules, state, state.cities().get(id)?, work))
            {
                return Some((work, slot));
            }
        }
    }
    None
}

pub(super) fn transfer(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    station: Station,
) {
    if let Some((work, slot)) = target(rules, w.state(), actor, station) {
        move_work(w, work, slot);
        inspire_if_themed(rules, w, slot);
    }
}

pub(super) fn deliver(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    work: Work,
) -> bool {
    let Some(source) = w.state().cities().get(work.slot.city) else {
        return false;
    };
    // AwardLoot stores a work index, not a reservation on either slot.
    // A successful escape removes that work in the target city, then
    // attempts placement, and awards the mission even if storage filled.
    if let Some(slot) = source
        .works
        .iter()
        .find(|w| {
            work.identity()
                .map_or(**w == work, |id| w.identity() == Some(id))
        })
        .map(|w| w.slot)
    {
        w.edit_works(slot.city, |items| items.retain(|item| item.slot != slot));
    }
    if let Some(slot) = w.state().players().get(actor).and_then(|p| {
        p.cities_in_slot_order()
            .find_map(|id| vacancy(rules, w.state(), w.state().cities().get(id)?, work))
    }) {
        w.edit_works(slot.city, |items| items.push(Work { slot, ..work }));
        inspire_if_themed(rules, w, slot);
    }
    true
}

fn move_work(w: &mut WorldMut<'_>, work: Work, slot: Slot) {
    w.edit_works(work.slot.city, |works| {
        works.retain(|item| item.slot != work.slot)
    });
    w.edit_works(slot.city, |works| works.push(Work { slot, ..work }));
}
