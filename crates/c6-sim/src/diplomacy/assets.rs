//! One-shot exchanges are checked as a group so outgoing works can make
//! room for incoming ones without applying any part of a rejected deal.
use crate::{GameEvent, espionage, progression::works};
use c6_core::{CityId, PlayerId};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    GameState, PlayerKind, WorldMut,
    diplomacy::{CitySettlement, Deal, Payment, Terms},
    works::{Slot, Work},
};

#[derive(Default)]
pub(super) struct Plan {
    immediate: Vec<(Work, Option<Slot>)>,
    held: Vec<(Work, Slot)>,
}

pub fn tradable_city(s: &GameState, id: CityId, from: PlayerId, to: PlayerId, peace: bool) -> bool {
    let Some(city) = s.cities().get(id) else {
        return false;
    };
    if city.owner != from
        || city.occupied
        || city.districts.is_empty()
        || s.players().get(from).is_none_or(|p| p.capital == id)
        || city.is_original_capital
            && s.players()
                .get(city.original_owner)
                .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        return false;
    }
    if peace || city.owner_before_occupation == Some(to) {
        return true;
    }
    city.hp == city.max_hp
        && city.outer_hp == city.outer_max_hp
        && !city.districts.iter().any(|&id| {
            s.districts()
                .get(id)
                .is_some_and(|d| d.max_hp > 0 && (d.hp < d.max_hp || d.outer_hp < d.outer_max_hp))
        })
}

pub(super) fn attached(t: &Terms, id: CityId) -> bool {
    t.give.cities.contains(&id)
        || t.request.cities.contains(&id)
        || t.peace
            .iter()
            .flatten()
            .any(|i| i.city == id && i.settlement == CitySettlement::Return)
}

fn outgoing(
    r: &CompiledRules,
    s: &GameState,
    t: &Terms,
    from: PlayerId,
    to: PlayerId,
    p: &Payment,
) -> Result<Vec<Work>, &'static str> {
    for (i, &id) in p.cities.iter().enumerate() {
        if p.cities[..i].contains(&id) || !tradable_city(s, id, from, to, t.peace.is_some()) {
            return Err("invalid or duplicate city exchange");
        }
    }
    for (i, &spy) in p.captives.iter().enumerate() {
        if p.captives[..i].contains(&spy)
            || s.cities()
                .get(s.players().get(to).unwrap().capital)
                .is_none()
        {
            return Err("duplicate captive or no capital for return");
        }
        espionage::validate(r, s, from, espionage::Order::Release { owner: to, spy })?;
    }
    let player = s.players().get(from).unwrap();
    p.works
        .iter()
        .enumerate()
        .map(|(i, id)| {
            if p.works[..i].contains(id) {
                return Err("duplicate Great Work");
            }
            player
                .cities
                .iter()
                .filter(|&&city| !attached(t, city))
                .filter_map(|&city| s.cities().get(city))
                .flat_map(|c| &c.works)
                .find(|w| w.identity() == Some(*id))
                .copied()
                .ok_or("Great Work unavailable")
        })
        .collect()
}

impl Plan {
    fn receive(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        t: &Terms,
        owner: PlayerId,
        incoming: &[Work],
        outgoing: &[Work],
        requested: bool,
    ) -> Result<(), &'static str> {
        if incoming.is_empty() {
            return Ok(());
        }
        let mut slots = Vec::new();
        for &id in &s.players().get(owner).unwrap().cities {
            if attached(t, id) {
                continue;
            }
            let c = s.cities().get(id).unwrap();
            for slot in works::city_slots(r, s, c) {
                let occupied = c.works.iter().any(|w| w.slot == slot);
                if !occupied || outgoing.iter().any(|w| w.slot == slot) {
                    slots.push((c, slot, occupied));
                }
            }
        }
        if incoming.len() > slots.len() {
            return Err("no room for Great Works");
        }
        let mut used = vec![false; slots.len()];
        let place = |work: &Work, used: &mut [bool], released: bool| {
            let index = slots
                .iter()
                .enumerate()
                .position(|(i, &(c, slot, occupied))| {
                    !used[i] && (released || !occupied) && works::compatible(r, s, c, slot, work)
                })?;
            used[index] = true;
            Some(slots[index].1)
        };
        // XP2 checks each item after tentatively placing all the others.
        for last in 0..incoming.len() {
            used.fill(false);
            for work in incoming[..last]
                .iter()
                .chain(&incoming[last + 1..])
                .chain(&incoming[last..=last])
            {
                place(work, &mut used, true).ok_or("no compatible Great Work slot")?;
            }
        }
        // Give items are enacted first, then requested items. Works that
        // need an occupied slot are held for a second pass after both sides
        // have released their outgoing works.
        used.fill(false);
        let mut held = Vec::new();
        for &work in incoming {
            let slot = place(&work, &mut used, requested);
            self.immediate.push((work, slot));
            if slot.is_none() {
                held.push(work);
            }
        }
        for work in held {
            let slot = place(&work, &mut used, true).ok_or("no slot after exchange")?;
            self.held.push((work, slot));
        }
        Ok(())
    }

    pub(super) fn prepare(
        r: &CompiledRules,
        s: &GameState,
        d: &Deal,
    ) -> Result<Self, &'static str> {
        let mut plan = Self::default();
        let t = &d.terms;
        let give = outgoing(r, s, t, d.from, d.to, &t.give)?;
        let take = outgoing(r, s, t, d.to, d.from, &t.request)?;
        plan.receive(r, s, t, d.to, &give, &take, false)?;
        plan.receive(r, s, t, d.from, &take, &give, true)?;
        Ok(plan)
    }

    pub(super) fn apply(
        self,
        r: &CompiledRules,
        ids: StockIds,
        w: &mut WorldMut<'_>,
        d: &mut Deal,
        events: &mut Vec<GameEvent>,
    ) {
        // Each successful receipt checks theming immediately. Even a museum
        // about to give away another piece can inspire Cultural Heritage.
        let place = |w: &mut WorldMut<'_>, work: Work, slot: Slot| {
            w.edit_works(slot.city, |v| v.push(Work { slot, ..work }));
            works::inspire_if_themed(r, w, slot);
        };
        for (work, slot) in self.immediate {
            w.edit_works(work.slot.city, |v| v.retain(|x| x.slot != work.slot));
            if let Some(slot) = slot {
                place(w, work, slot);
            }
        }
        for (work, slot) in self.held {
            place(w, work, slot);
        }
        for (from, to, p) in [
            (d.from, d.to, &mut d.terms.give),
            (d.to, d.from, &mut d.terms.request),
        ] {
            for city in p.cities.drain(..) {
                super::conquest::exchange(r, w, city, from, to);
            }
            for spy in p.captives.drain(..) {
                espionage::apply(
                    r,
                    ids,
                    w,
                    from,
                    espionage::Order::Release { owner: to, spy },
                    events,
                );
            }
            p.works.clear();
        }
    }
}
