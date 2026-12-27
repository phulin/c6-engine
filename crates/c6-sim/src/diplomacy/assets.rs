//! One-shot exchanges are checked as a group so outgoing works can make
//! room for incoming ones without applying any part of a rejected deal.
mod settlement;
use crate::{GameEvent, espionage, progression::works};
use c6_core::{CityId, PlayerId};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    GameState, PlayerKind, WorldMut,
    diplomacy::{Attachment, CitySettlement, CityTerm, Deal, Exchange, Payment, Terms},
    works::{Slot, Work},
};
use settlement::{Item, Ledger};

#[derive(Default)]
pub(super) struct Plan {
    steps: Vec<Step>,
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

enum Step {
    Item(PlayerId, Item),
    Work(Work, Option<Slot>),
    City(CityId, PlayerId, PlayerId),
    Captive(PlayerId, PlayerId, u16),
    Peace(CityTerm),
}

/// Cities::MakeAssociated adds locked work and resource items at negotiation
/// time. Resource amounts use extraction definitions without empire bonuses.
pub(super) fn bind(r: &CompiledRules, s: &GameState, d: &mut Deal) -> Result<(), &'static str> {
    let t = &mut d.terms;
    for (from, to, p) in [(d.from, d.to, &t.give), (d.to, d.from, &t.request)] {
        let recipient = s.players().get(to).unwrap();
        for &spy in &p.captives {
            let agent = recipient
                .espionage
                .spies
                .get(usize::from(spy))
                .and_then(Option::as_ref)
                .filter(|a| a.captured_by == Some(from))
                .ok_or("invalid prisoner")?;
            if let Some(name) = agent.citizen {
                t.attachments.push(Attachment::Prisoner {
                    owner: to,
                    spy,
                    name,
                });
            }
        }
        let player = s.players().get(from).unwrap();
        let returns = t
            .peace
            .iter()
            .flatten()
            .filter(|i| i.occupier == from && i.settlement == CitySettlement::Return)
            .map(|i| i.city);
        for city in p.cities.iter().copied().chain(returns) {
            let c = s
                .cities()
                .get(city)
                .filter(|c| c.owner == from)
                .ok_or("invalid city")?;
            for slot in works::receiving_slots(r, s, c) {
                if let Some(work) = c
                    .works
                    .iter()
                    .find(|w| w.slot == slot)
                    .and_then(Work::identity)
                {
                    t.attachments.push(Attachment::Work { city, work });
                }
            }
            let b = s.board();
            for &plot in &c.territory {
                let Some(kind) = b.resource(plot) else {
                    continue;
                };
                let def = r.resource(kind);
                if !s.sees_resource(player, def)
                    || !matches!(
                        def.class,
                        c6_rules::ResourceClass::Strategic | c6_rules::ResourceClass::Luxury
                    )
                {
                    continue;
                }
                let district = b
                    .district(plot)
                    .and_then(|i| s.districts().get(i))
                    .is_some_and(|x| x.completed && !x.pillaged);
                if !district
                    && (b.improvement(plot) != Some(def.improvement_on(b.terrain(plot)))
                        || b.is_improvement_pillaged(plot))
                {
                    continue;
                }
                let n = if def.class == c6_rules::ResourceClass::Luxury {
                    1
                } else {
                    def.extraction
                };
                let prior = t.attachments.iter_mut().find_map(|a| match a {
                    Attachment::Resource {
                        city: id,
                        kind: k,
                        amount,
                    } if *id == city && *k == kind => Some(amount),
                    _ => None,
                });
                if let Some(amount) = prior {
                    *amount += n;
                } else {
                    t.attachments.push(Attachment::Resource {
                        city,
                        kind,
                        amount: n,
                    });
                }
            }
        }
    }
    Ok(())
}

fn find_work(
    s: &GameState,
    from: PlayerId,
    id: c6_state::works::WorkIdentity,
) -> Result<Work, &'static str> {
    s.players()
        .get(from)
        .unwrap()
        .cities
        .iter()
        .filter_map(|&i| s.cities().get(i))
        .flat_map(|c| &c.works)
        .find(|w| w.identity() == Some(id))
        .copied()
        .ok_or("Great Work unavailable")
}

#[derive(Default)]
struct Outgoing {
    works: Vec<Work>,
    prisoners: Vec<u16>,
    attached: Vec<Work>,
}

fn outgoing(
    s: &GameState,
    t: &Terms,
    from: PlayerId,
    to: PlayerId,
    p: &Payment,
) -> Result<Outgoing, &'static str> {
    for (i, &id) in p.cities.iter().enumerate() {
        if p.cities[..i].contains(&id) || !tradable_city(s, id, from, to, t.peace.is_some()) {
            return Err("invalid or duplicate city exchange");
        }
    }
    let mut out = Outgoing::default();
    let recipient = s.players().get(to).unwrap();
    for &spy in &p.captives {
        let name = t.attachments.iter().find_map(|a| match *a {
            Attachment::Prisoner {
                owner,
                spy: id,
                name,
            } if owner == to && id == spy => Some(name),
            _ => None,
        });
        // Captive::IsValid and Enact use the name, never the position in
        // the prison. Unnamed scenario agents only have their roster ID.
        let actual = recipient
            .captives_held_by(from)
            .find(|&i| {
                let agent = recipient.espionage.spies[usize::from(i)].unwrap();
                agent.citizen == name && (name.is_some() || spy == i)
            })
            .ok_or("invalid captive")?;
        if out.prisoners.contains(&actual) {
            return Err("duplicate captive");
        }
        out.prisoners.push(actual);
    }
    for a in &t.attachments {
        if let Attachment::Work { city, work } = *a
            && s.cities().get(city).is_some_and(|c| c.owner == from)
        {
            out.attached.push(find_work(s, from, work)?);
        }
    }
    for (i, &id) in p.works.iter().enumerate() {
        let work = find_work(s, from, id)?;
        if p.works[..i].contains(&id) || attached(t, work.slot.city) || out.attached.contains(&work)
        {
            return Err("duplicate or attached Great Work");
        }
        out.works.push(work);
    }
    Ok(out)
}

/// HasSlotsForGreatWorks checks each independent item last, counting
/// the city's child works in the other items.
fn check_slots(
    r: &CompiledRules,
    s: &GameState,
    owner: PlayerId,
    incoming: &Outgoing,
    outgoing: &Outgoing,
) -> Result<(), &'static str> {
    if incoming.works.is_empty() {
        return Ok(());
    }
    let mut slots = Vec::new();
    for id in s.players().get(owner).unwrap().cities_in_slot_order() {
        let c = s.cities().get(id).unwrap();
        for slot in works::receiving_slots(r, s, c) {
            if !c.works.iter().any(|w| w.slot == slot)
                || outgoing
                    .works
                    .iter()
                    .chain(&outgoing.attached)
                    .any(|w| w.slot == slot)
            {
                slots.push((c, slot));
            }
        }
    }
    let mut used = vec![false; slots.len()];
    let items = &incoming.works;
    for last in 0..items.len() {
        used.fill(false);
        for work in items[..last]
            .iter()
            .chain(&items[last + 1..])
            .chain(&incoming.attached)
            .chain(&items[last..=last])
        {
            let i = slots
                .iter()
                .enumerate()
                .position(|(i, &(c, slot))| !used[i] && works::compatible(r, s, c, slot, work))
                .ok_or("no compatible Great Work slot")?;
            used[i] = true;
        }
    }
    Ok(())
}

impl Plan {
    pub(super) fn prepare(
        r: &CompiledRules,
        s: &GameState,
        d: &Deal,
    ) -> Result<Self, &'static str> {
        use Exchange::*;
        let t = &d.terms;
        let give = outgoing(s, t, d.from, d.to, &t.give)?;
        let take = outgoing(s, t, d.to, d.from, &t.request)?;
        check_slots(r, s, d.to, &give, &take)?;
        check_slots(r, s, d.from, &take, &give)?;
        let mut plan = Self::default();
        let mut lists = [
            (GiveGold, usize::from(t.give.gold > 0)),
            (GiveFavor, usize::from(t.give.favor > 0)),
            (GiveResource, t.give.resources.len()),
            (GiveGoldPerTurn, usize::from(t.give.gold_per_turn > 0)),
            (RequestGold, usize::from(t.request.gold > 0)),
            (RequestFavor, usize::from(t.request.favor > 0)),
            (RequestResource, t.request.resources.len()),
            (RequestGoldPerTurn, usize::from(t.request.gold_per_turn > 0)),
            (GiveWork, give.works.len()),
            (RequestWork, take.works.len()),
            (GiveCity, t.give.cities.len()),
            (GiveCaptive, give.prisoners.len()),
            (RequestCity, t.request.cities.len()),
            (RequestCaptive, take.prisoners.len()),
            (PeaceCity, t.peace.as_ref().map_or(0, Vec::len)),
            (GiveOpenBorders, usize::from(t.give.open_borders)),
            (RequestOpenBorders, usize::from(t.request.open_borders)),
            (Alliance, usize::from(t.alliance.is_some())),
        ];
        let count: usize = lists.iter().map(|&(_, n)| n).sum();
        let physical = |kind: Exchange| {
            matches!(
                kind,
                GiveWork
                    | RequestWork
                    | GiveCity
                    | RequestCity
                    | GiveCaptive
                    | RequestCaptive
                    | PeaceCity
            )
        };
        let full_order = t.exchange_order.iter().any(|&kind| !physical(kind));
        let ordered: usize = lists
            .iter()
            .filter(|(kind, _)| full_order || physical(*kind))
            .map(|(_, n)| *n)
            .sum();
        if !t.exchange_order.is_empty() && ordered != t.exchange_order.len() {
            return Err("incomplete exchange order");
        }
        if count == 0 {
            return Ok(plan);
        }
        let mut held = Vec::new();
        // Model physical occupancy in enactment order. A held work frees its
        // old slot immediately. It is retried after the final item.
        let mut slots = Vec::new();
        if !give.works.is_empty() || !take.works.is_empty() {
            for owner in [d.from, d.to] {
                for id in s.players().get(owner).unwrap().cities_in_slot_order() {
                    let c = s.cities().get(id).unwrap();
                    for slot in works::receiving_slots(r, s, c) {
                        slots.push((
                            owner,
                            slot,
                            attached(t, id) || c.works.iter().any(|w| w.slot == slot),
                        ));
                    }
                }
            }
        }
        let place = |slots: &mut Vec<(PlayerId, Slot, bool)>, to, work: Work| {
            let (_, slot, occupied) = slots.iter_mut().find(|(owner, slot, busy)| {
                *owner == to
                    && !*busy
                    && works::compatible(r, s, s.cities().get(slot.city).unwrap(), *slot, &work)
            })?;
            *occupied = true;
            Some(*slot)
        };
        let mut order = t.exchange_order.iter();
        for _ in 0..count {
            let &(next, _) = lists.iter().find(|(_, n)| *n > 0).unwrap();
            let selected = if full_order || physical(next) {
                order.next().copied().unwrap_or(next)
            } else {
                next
            };
            let (kind, n) = lists
                .iter_mut()
                .find(|(k, n)| *n > 0 && *k == selected)
                .ok_or("invalid exchange order")?;
            let (from, to, p, out) = match kind {
                GiveCity | GiveWork | GiveCaptive | GiveGold | GiveFavor | GiveResource
                | GiveGoldPerTurn | GiveOpenBorders | Alliance => (d.from, d.to, &t.give, &give),
                _ => (d.to, d.from, &t.request, &take),
            };
            let step = match kind {
                GiveGold | RequestGold => Step::Item(from, Item::Gold(p.gold)),
                GiveFavor | RequestFavor => Step::Item(from, Item::Favor(p.favor)),
                GiveGoldPerTurn | RequestGoldPerTurn => {
                    Step::Item(from, Item::Income(p.gold_per_turn))
                }
                GiveOpenBorders | RequestOpenBorders => Step::Item(from, Item::Access),
                Alliance => Step::Item(from, Item::Alliance),
                GiveResource | RequestResource => {
                    let (kind, n) = p.resources[p.resources.len() - *n];
                    Step::Item(from, Item::Resource(kind, n))
                }
                GiveWork | RequestWork => {
                    let work = out.works[out.works.len() - *n];
                    let src = slots
                        .iter_mut()
                        .find(|(_, slot, _)| *slot == work.slot)
                        .ok_or("missing source slot")?;
                    src.2 = false;
                    let dest = place(&mut slots, to, work);
                    if dest.is_none() {
                        held.push((to, work))
                    }
                    Step::Work(work, dest)
                }
                GiveCity | RequestCity => Step::City(p.cities[p.cities.len() - *n], from, to),
                GiveCaptive | RequestCaptive => {
                    Step::Captive(from, to, out.prisoners[out.prisoners.len() - *n])
                }
                PeaceCity => {
                    let items = t.peace.as_ref().unwrap();
                    Step::Peace(items[items.len() - *n])
                }
            };
            *n -= 1;
            let moved = match step {
                Step::City(id, _, recipient) => Some((id, recipient)),
                Step::Peace(term) if term.settlement == CitySettlement::Return => {
                    Some((term.city, d.partner(term.occupier).unwrap()))
                }
                _ => None,
            };
            if let Some((id, recipient)) = moved {
                slots.sort_by_key(|(_, slot, _)| slot.city == id);
                for (owner, slot, busy) in &mut slots {
                    if slot.city == id {
                        *owner = recipient;
                        *busy = s
                            .cities()
                            .get(id)
                            .unwrap()
                            .works
                            .iter()
                            .any(|w| w.slot == *slot)
                    }
                }
            }
            plan.steps.push(step);
        }
        for (to, work) in held {
            let slot = place(&mut slots, to, work).ok_or("no slot after exchange")?;
            plan.held.push((work, slot));
        }
        Ok(plan)
    }

    pub(super) fn apply(
        self,
        r: &CompiledRules,
        ids: StockIds,
        w: &mut WorldMut<'_>,
        d: &Deal,
        events: &mut Vec<GameEvent>,
    ) {
        let place = |w: &mut WorldMut<'_>, work: Work, slot: Slot| {
            w.edit_works(slot.city, |v| v.push(Work { slot, ..work }));
            works::inspire_if_themed(r, w, slot);
        };
        let mut ledger = Ledger::default();
        for step in self.steps {
            match step {
                Step::Item(from, item) => ledger.enact(r, ids, w, d, from, item),
                Step::Work(work, slot) => {
                    w.edit_works(work.slot.city, |v| v.retain(|x| x.slot != work.slot));
                    if let Some(slot) = slot {
                        place(w, work, slot)
                    }
                }
                Step::City(id, from, to) => super::conquest::exchange(r, w, id, from, to),
                Step::Peace(term) => super::conquest::settle(r, w, d.from, d.to, &[term], events),
                Step::Captive(from, to, spy) => {
                    let release = espionage::Order::Release { owner: to, spy };
                    if espionage::validate(r, w.state(), from, release).is_ok() {
                        espionage::apply(r, ids, w, from, release, events);
                    }
                }
            }
        }
        // Associated items are appended by Validate. Luxury children are
        // zero-duration and have no transfer. Accumulating children debit
        // the old stock (clamped to zero) and credit the full stated rate.
        for &a in &d.terms.attachments {
            if let Attachment::Resource { city, kind, amount } = a
                && r.resource(kind).class == c6_rules::ResourceClass::Strategic
            {
                let to = w.state().cities().get(city).unwrap().owner;
                let from = if d.from == to { d.to } else { d.from };
                settlement::ship(w, from, to, kind, amount);
            }
        }
        for (work, slot) in self.held {
            place(w, work, slot)
        }
        // Friendship persists under an alliance until their common end.
        // Retire its standalone clock after all payment indices are consumed.
        if d.terms.alliance.is_some()
            && let Some(index) = w
                .state()
                .diplomacy()
                .deals()
                .iter()
                .position(|old| old.active && old.between(d.from, d.to) && old.terms.friendship)
        {
            w.remove_deal(index);
        }
    }
}
