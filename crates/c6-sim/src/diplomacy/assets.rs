//! One-shot exchanges are checked as a group so outgoing works can make
//! room for incoming ones without applying any part of a rejected deal.
mod settlement;
use crate::WorldMut;
use crate::state::{
    GameState, PlayerKind,
    diplomacy::{Attachment, CitySettlement, CityTerm, Deal, Exchange, Payment, Terms},
    works::{Work, WorkIdentity},
};
use crate::{GameEvent, espionage, progression::works};
use c6_core::{CityId, PlayerId};
use c6_rules::{CompiledRules, StockIds};
use settlement::{Item, Ledger};

#[derive(Default)]
pub(super) struct Plan {
    steps: Vec<Step>,
}

pub fn tradable_city(s: &GameState, id: CityId, from: PlayerId, to: PlayerId, peace: bool) -> bool {
    let Some(city) = s.cities().get(id) else {
        return false;
    };
    if !valid_city(s, id, from)
        || city.occupied
        || city.districts.is_empty()
        || s.players().get(from).is_none_or(|p| p.capital == id)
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

/// Cities::IsValid checks the negotiated city identity and original-capital
/// restriction. Damage only limits the initial CreatePossible selection.
fn valid_city(s: &GameState, id: CityId, from: PlayerId) -> bool {
    s.cities().get(id).is_some_and(|city| {
        city.owner == from
            && (city.occupied
                || !city.is_original_capital
                || s.players()
                    .get(city.original_owner)
                    .is_none_or(|p| p.kind != PlayerKind::Major))
    })
}

enum Step {
    Item(PlayerId, Exchange, Item),
    Work(PlayerId, WorkIdentity),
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
    }
    use Exchange::*;
    for (kind, n) in ordered_items(t)? {
        let (city, from, transfer) = match kind {
            GiveCity => (t.give.cities[t.give.cities.len() - n], d.from, true),
            RequestCity => (t.request.cities[t.request.cities.len() - n], d.to, true),
            PeaceCity => {
                let list = t.peace.as_ref().unwrap();
                let term = list[list.len() - n];
                (
                    term.city,
                    term.occupier,
                    term.settlement == CitySettlement::Return,
                )
            }
            _ => continue,
        };
        let player = s.players().get(from).unwrap();
        let c = s
            .cities()
            .get(city)
            .filter(|c| c.owner == from)
            .ok_or("invalid city")?;
        t.attachments.push(Attachment::City {
            city,
            generation: c.ownership_generation,
        });
        // Cession keeps the existing owner and has no associated shipments.
        if !transfer {
            continue;
        }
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
            if b.owner(plot) != Some(from)
                || !s.sees_resource(player, def)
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
    Ok(())
}

/// CreatePossible and IsInCity walk the player's city list, then each
/// collection and slot in insertion order, including repeated collections.
pub fn tradable_works<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    from: PlayerId,
) -> impl Iterator<Item = Work> + 'a {
    s.players()
        .get(from)
        .into_iter()
        .flat_map(|p| p.cities_in_slot_order())
        .filter_map(|id| s.cities().get(id))
        .flat_map(move |c| {
            works::receiving_slots(r, s, c)
                .filter_map(move |slot| c.works.iter().find(|work| work.slot == slot).copied())
        })
}

fn receive(r: &CompiledRules, w: &mut WorldMut<'_>, to: PlayerId, work: Work) -> bool {
    let s = w.state();
    let Some(slot) = s
        .players()
        .get(to)
        .unwrap()
        .cities_in_slot_order()
        .find_map(|id| works::vacancy(r, s, s.cities().get(id)?, work))
    else {
        return false;
    };
    w.edit_works(slot.city, |v| v.push(Work { slot, ..work }));
    works::inspire_if_themed(r, w, slot);
    true
}

#[derive(Default)]
struct Outgoing {
    works: Vec<Work>,
    prisoners: Vec<u16>,
    attached: Vec<Work>,
}

fn outgoing(
    r: &CompiledRules,
    accepting: bool,
    s: &GameState,
    t: &Terms,
    from: PlayerId,
    to: PlayerId,
    p: &Payment,
) -> Result<Outgoing, &'static str> {
    for (i, &id) in p.cities.iter().enumerate() {
        if p.cities[..i].contains(&id)
            || t.peace.iter().flatten().any(|term| term.city == id)
            || !valid_city(s, id, from)
            || (!accepting && !tradable_city(s, id, from, to, t.peace.is_some()))
        {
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
    let find_work = |id| {
        tradable_works(r, s, from)
            .find(|work| work.identity() == Some(id))
            .ok_or("Great Work unavailable")
    };
    for a in &t.attachments {
        if let Attachment::Work { city, work } = *a
            && s.cities().get(city).is_some_and(|c| c.owner == from)
        {
            out.attached.push(find_work(work)?);
        }
    }
    for (i, &id) in p.works.iter().enumerate() {
        let work = find_work(id)?;
        if p.works[..i].contains(&id) || out.attached.contains(&work) {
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

/// The item list determines both the order of the locked children added
/// during negotiation and the order in which assets subsequently move.
/// The count includes the current item and indexes its directional list.
pub(super) fn ordered_items(t: &Terms) -> Result<Vec<(Exchange, usize)>, &'static str> {
    use Exchange::*;
    let mut lists = [
        (GiveGold, usize::from(t.give.gold > 0)),
        (GiveFavor, usize::from(t.give.favor > 0)),
        (GiveResource, t.give.resources.len()),
        (GiveGoldPerTurn, usize::from(t.give.gold_per_turn > 0)),
        (RequestGold, usize::from(t.request.gold > 0)),
        (RequestFavor, usize::from(t.request.favor > 0)),
        (RequestResource, t.request.resources.len()),
        (RequestGoldPerTurn, usize::from(t.request.gold_per_turn > 0)),
        (GiveWork, t.give.works.len()),
        (RequestWork, t.request.works.len()),
        (GiveCity, t.give.cities.len()),
        (GiveCaptive, t.give.captives.len()),
        (RequestCity, t.request.cities.len()),
        (RequestCaptive, t.request.captives.len()),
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
        return Ok(Vec::new());
    }
    let mut result = Vec::with_capacity(count);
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

        result.push((*kind, *n));
        *n -= 1;
    }
    Ok(result)
}

impl Plan {
    pub(super) fn prepare(
        r: &CompiledRules,
        s: &GameState,
        d: &Deal,
        accepting: bool,
    ) -> Result<Self, &'static str> {
        use Exchange::*;
        let t = &d.terms;
        if accepting && t.attachments.iter().any(|a| matches!(*a,
            Attachment::City { city, generation } if s.cities().get(city).is_none_or(|c| c.ownership_generation != generation)
        )) {
            return Err("negotiated city no longer exists");
        }
        let give = outgoing(r, accepting, s, t, d.from, d.to, &t.give)?;
        let take = outgoing(r, accepting, s, t, d.to, d.from, &t.request)?;
        check_slots(r, s, d.to, &give, &take)?;
        check_slots(r, s, d.from, &take, &give)?;
        let mut plan = Self::default();
        for (kind, n) in ordered_items(t)? {
            let (from, to, p, out) = match kind {
                GiveCity | GiveWork | GiveCaptive | GiveGold | GiveFavor | GiveResource
                | GiveGoldPerTurn | GiveOpenBorders | Alliance => (d.from, d.to, &t.give, &give),
                _ => (d.to, d.from, &t.request, &take),
            };
            let step = match kind {
                GiveGold | RequestGold => Step::Item(from, kind, Item::Gold(p.gold)),
                GiveFavor | RequestFavor => Step::Item(from, kind, Item::Favor(p.favor)),
                GiveGoldPerTurn | RequestGoldPerTurn => {
                    Step::Item(from, kind, Item::Income(p.gold_per_turn))
                }
                GiveOpenBorders | RequestOpenBorders => Step::Item(from, kind, Item::Access),
                Alliance => Step::Item(from, kind, Item::Alliance),
                GiveResource | RequestResource => {
                    let (resource, n) = p.resources[p.resources.len() - n];
                    Step::Item(from, kind, Item::Resource(resource, n))
                }
                GiveWork | RequestWork => Step::Work(from, p.works[p.works.len() - n]),
                GiveCity | RequestCity => Step::City(p.cities[p.cities.len() - n], from, to),
                GiveCaptive | RequestCaptive => {
                    Step::Captive(from, to, out.prisoners[out.prisoners.len() - n])
                }
                PeaceCity => {
                    let items = t.peace.as_ref().unwrap();
                    Step::Peace(items[items.len() - n])
                }
            };
            plan.steps.push(step);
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
        let mut held = Vec::new();
        let mut ledger = Ledger::default();
        for step in self.steps {
            match step {
                Step::Item(from, kind, item) => ledger.enact(r, ids, w, d, from, kind, item),
                Step::Work(from, id) => {
                    // City transfers may already have moved the work, rebuilt
                    // its venue or recycled an earlier receiving city slot.
                    let source =
                        tradable_works(r, w.state(), from).find(|work| work.identity() == Some(id));
                    if let Some(work) = source {
                        w.edit_works(work.slot.city, |v| v.retain(|x| x.slot != work.slot));
                        let to = d.partner(from).unwrap();
                        if !receive(r, w, to, work) {
                            held.push((to, work));
                        }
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
                settlement::ship(r, w, from, to, kind, amount);
            }
        }
        // GreatWork::PostEnact makes exactly one more attempt. A work
        // with no remaining host stays out of every city's collection.
        for (to, work) in held {
            receive(r, w, to, work);
        }
        // GetNextCapturedCityID scans the finished recipient list. A
        // later transfer can reuse an earlier slot than the first gift.
        let actor = w.state().active_player();
        if d.partner(actor).is_some()
            && (!d.terms.give.cities.is_empty()
                || !d.terms.request.cities.is_empty()
                || d.terms.peace.is_some())
        {
            crate::lifecycle::ownership::queue_accession(w, actor);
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
