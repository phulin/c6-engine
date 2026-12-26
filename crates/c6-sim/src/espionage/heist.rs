//! A heist checks the target's buildings in definition order, then slot
//! order. The victim's works vector can be in any order after swaps.
use super::{CompiledRules, GameState, Mission, PlayerId, PlayerKind, Station, WorldMut, district};
use crate::progression::works::{inspire_if_themed, slots, vacancy};
use c6_state::works::{Slot, Work};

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
    let theater = state.districts().get(id)?.kind;
    let player = state.players().get(actor)?;
    let city = state.cities().get(station.city)?;
    for i in city.buildings.iter_ones() {
        let building = &rules.buildings[i];
        if slots(rules, city, building.kind) == 0
            || (building.district != theater
                && rules.district(theater).replaces != Some(building.district))
        {
            continue;
        }
        for index in 0..slots(rules, city, building.kind) {
            let Some(&work) = city.works.iter().find(|w| {
                w.slot.venue == c6_state::works::Venue::Building(building.kind)
                    && w.slot.index == index
            }) else {
                continue;
            };
            if let Some(slot) = player
                .cities
                .iter()
                .find_map(|&id| vacancy(rules, state, state.cities().get(id)?, work))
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
    if !source.works.contains(&work) {
        return false;
    }
    let Some(slot) = w.state().players().get(actor).and_then(|p| {
        p.cities
            .iter()
            .find_map(|&id| vacancy(rules, w.state(), w.state().cities().get(id)?, work))
    }) else {
        return false;
    };
    move_work(w, work, slot);
    inspire_if_themed(rules, w, slot);
    true
}

fn move_work(w: &mut WorldMut<'_>, work: Work, slot: Slot) {
    w.edit_works(work.slot.city, |works| {
        works.retain(|item| item.slot != work.slot)
    });
    w.edit_works(slot.city, |works| works.push(Work { slot, ..work }));
}
