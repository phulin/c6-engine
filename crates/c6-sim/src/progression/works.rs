//! Great Work creation, display, theming and transfers.
mod overview;
pub use overview::{MoveStatus, MuseumProgress, move_status, museum_progress};

use crate::GameEvent;
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{
    City, GameState,
    works::{Authorship, Slot, Venue, Work},
};
use c6_core::{BuildingKind, PlayerId, UnitId, Yields};
use c6_rules::{
    CompiledRules, WorkKind,
    works::{Artwork, Collection, Object, WorkId},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Create { creator: UnitId, slot: Slot },
    Move { from: Slot, to: Slot },
}

pub fn output(city: &City) -> (Yields, i32) {
    let (y, t, relics) = output_with_theme(
        c6_rules::stock_rules().0,
        city,
        RelicBonus::default(),
        None,
        |_| false,
        |_| (Yields::ZERO, 0),
        |_, _| {},
    );
    (y, t + relics)
}

pub fn owner_output(rules: &CompiledRules, state: &GameState, city: &City) -> (Yields, i32) {
    let (y, t, relics) = split_output(rules, state, city, |_, _| {});
    (y, t + relics)
}

pub(super) fn split_output(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    record: impl FnMut(Venue, i32),
) -> (Yields, i32, i32) {
    if city.works.is_empty() {
        return (Yields::ZERO, 0, 0);
    }
    let auto = crate::modifiers::has_flag(
        rules,
        state,
        c6_rules::RuleFlag::AutomaticTheme,
        &crate::modifiers::EvalContext::for_player(city.owner),
    );
    let bonus = |channel| {
        crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::City,
            channel,
            &crate::modifiers::EvalContext::for_city(city.owner, city.id),
        )
    };
    output_with_theme(
        rules,
        city,
        RelicBonus {
            both: bonus(c6_rules::Channel::RelicPercent),
            faith: bonus(c6_rules::Channel::RelicFaithPercent),
        },
        crate::diplomacy::congress::major_effects(state, city.owner),
        |venue| auto && auto_eligible(rules, city, venue),
        |kind| {
            let mut ctx = crate::modifiers::EvalContext::for_city(city.owner, city.id);
            ctx.city.work = Some(kind);
            let extra = crate::modifiers::sum_i32(
                rules,
                state,
                c6_rules::TargetKind::City,
                c6_rules::Channel::WorkTourismPercent,
                &ctx,
            );
            let flat = crate::modifiers::sum_yields(
                rules,
                state,
                c6_rules::TargetKind::City,
                c6_rules::Channel::WorkYield,
                &ctx,
            );
            let percent = if kind == WorkKind::Relic {
                extra + super::culture::religious_tourism_bonus(rules, state, city)
            } else {
                extra
            };
            (flat, percent)
        },
        record,
    )
}

/// Effective capacity of an existing collection, including extra slots.
pub fn slots(rules: &CompiledRules, city: &City, building: BuildingKind) -> u8 {
    rules
        .buildings
        .get(building.index())
        .filter(|_| city.has_building(building) || city.venues.contains(&Venue::Building(building)))
        .map_or(0, |b| {
            b.work_slots
                + if city.medici_bank == Some(building) {
                    2
                } else {
                    0
                }
        })
}

fn capacity(r: &CompiledRules, c: &City, venue: Venue) -> u8 {
    match venue {
        Venue::Building(kind) => slots(r, c, kind),
        Venue::Wonder(kind) => r.wonders.get(kind.index()).map_or(0, |d| d.work_slots),
    }
}

fn collection(r: &CompiledRules, venue: Venue) -> Collection {
    match venue {
        Venue::Building(kind) => r.building(kind).collection,
        Venue::Wonder(kind) => r.wonder(kind).collection,
    }
}

fn auto_eligible(r: &CompiledRules, c: &City, venue: Venue) -> bool {
    let minimum = match venue {
        Venue::Building(_) => 3,
        Venue::Wonder(_) => 2,
    };
    capacity(r, c, venue) >= minimum && full(r, c, venue)
}

pub(super) fn venues<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    c: &'a City,
) -> impl Iterator<Item = Venue> + 'a {
    // AddGreatWorkSlots appends on completion. A captured capital can
    // therefore have older collections ahead of its newly added Palace.
    let unregistered = c
        .buildings
        .iter_ones()
        .filter(|&i| r.buildings[i].work_slots > 0 || c.medici_bank == Some(r.buildings[i].kind))
        .map(|i| Venue::Building(r.buildings[i].kind))
        .chain(
            r.wonders
                .iter()
                .filter(move |d| d.work_slots > 0 && s.wonder_city(d.kind) == Some(c.id))
                .map(|d| Venue::Wonder(d.kind)),
        );
    // Low-level state construction may have placed structures directly.
    c.venues
        .iter()
        .copied()
        .chain(unregistered.filter(|v| !c.venues.contains(v)))
}

/// Directed commands and GetGreatWorkInSlot address the first row for
/// each building. Automatic placement scans every copy in insertion order.
pub fn city_slots<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    c: &'a City,
) -> impl Iterator<Item = Slot> + 'a {
    receiving_slots(r, s, c).filter(move |slot| slot.index < capacity(r, c, slot.venue))
}

/// SetBuildingLocation appends a collection when a structure is placed,
/// even when transfer left an older row for that building. Give the later
/// rows disjoint internal indices without changing their insertion order.
pub(crate) fn receiving_slots<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    c: &'a City,
) -> impl Iterator<Item = Slot> + 'a {
    venues(r, s, c).enumerate().flat_map(move |(i, venue)| {
        let size = capacity(r, c, venue);
        let prior = c.venues.iter().take(i).filter(|&&v| v == venue).count();
        let start = prior * usize::from(size);
        (start..start + usize::from(size))
            .filter_map(|i| u8::try_from(i).ok())
            .map(move |index| Slot {
                city: c.id,
                venue,
                index,
            })
    })
}

fn art(work: &Work) -> Option<Artwork> {
    match work.authorship?.id.object()? {
        Object::Art(form) => Some(form),
        _ => None,
    }
}

pub fn themed(rules: &CompiledRules, city: &City, venue: Venue) -> bool {
    let Venue::Building(building) = venue else {
        return false;
    };
    match rules.building(building).collection {
        Collection::Dedicated(WorkKind::Artifact) => {
            all_rows_full(rules, city, venue) && super::archaeology::themed(city, building)
        }
        Collection::Dedicated(WorkKind::Art) => {
            if !all_rows_full(rules, city, venue) {
                return false;
            }
            let mut form = None;
            for work in city.works.iter().filter(|w| w.slot.venue == venue) {
                let Some(subtype) = art(work) else {
                    return false;
                };
                // Unlike the reduced yield for duplicate artists within a
                // row, manual theming compares every row of the building.
                if form.is_some_and(|f| f != subtype)
                    || city.works.iter().any(|other| {
                        other.slot.venue == venue
                            && other.slot.index < work.slot.index
                            && other.authorship.map(|a| a.id.person)
                                == work.authorship.map(|a| a.id.person)
                    })
                {
                    return false;
                }
                form = Some(subtype);
            }
            form.is_some()
        }
        _ => false,
    }
}

fn heritage(congress: Option<&crate::state::congress::Congress>, work: &Work) -> Option<bool> {
    congress?.outcome(crate::state::congress::Target::Heritage(object_type(work)?))
}

fn duplicate_artist(
    rules: &CompiledRules,
    city: &City,
    work: &Work,
    congress: Option<&crate::state::congress::Congress>,
) -> bool {
    let Some(artist) = work.authorship.map(|a| a.id.person) else {
        return false;
    };
    let size = capacity(rules, city, work.slot.venue).max(1);
    city.works.iter().any(|other| {
        other.slot.venue == work.slot.venue
            && other.slot.index / size == work.slot.index / size
            && other.slot.index < work.slot.index
            && other.authorship.is_some_and(|a| a.id.person == artist)
            && heritage(congress, other) != Some(false)
    })
}

pub(crate) fn inspire_if_themed(r: &CompiledRules, w: &mut WorldMut<'_>, slot: Slot) {
    let Some(def) = r.archaeology else {
        return;
    };
    let Some(c) = w.state().cities().get(slot.city) else {
        return;
    };
    if themed(r, c, slot.venue) || automatic_theme(r, w.state(), c, slot.venue) {
        super::boost_civic(r, w, c.owner, def.heritage);
    }
}

fn all_rows_full(rules: &CompiledRules, city: &City, venue: Venue) -> bool {
    let rows = city.venues.iter().filter(|&&v| v == venue).count().max(1);
    let size = usize::from(capacity(rules, city, venue));
    size != 0 && city.works.iter().filter(|w| w.slot.venue == venue).count() == size * rows
}

fn full(rules: &CompiledRules, city: &City, venue: Venue) -> bool {
    // Directed moves and automatic theming inspect the first collection row.
    let size = capacity(rules, city, venue);
    size != 0
        && city
            .works
            .iter()
            .filter(|w| w.slot.venue == venue && w.slot.index < size)
            .count()
            == usize::from(size)
}

pub(super) fn automatic_theme(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    venue: Venue,
) -> bool {
    auto_eligible(rules, city, venue)
        && crate::modifiers::has_flag(
            rules,
            state,
            c6_rules::RuleFlag::AutomaticTheme,
            &crate::modifiers::EvalContext::for_player(city.owner),
        )
}

fn object_type(work: &Work) -> Option<crate::state::congress::WorkObject> {
    use crate::state::congress::WorkObject as O;
    Some(match work.kind {
        WorkKind::Writing => O::Writing,
        WorkKind::Music => O::Music,
        WorkKind::Product(..) => return None,
        WorkKind::Artifact => O::Artifact,
        WorkKind::Relic => O::Relic,
        WorkKind::Art => match work.authorship?.id.object()? {
            Object::Art(Artwork::Sculpture) => O::Sculpture,
            Object::Art(Artwork::Religious) => O::Religious,
            Object::Art(Artwork::Landscape) => O::Landscape,
            Object::Art(Artwork::Portrait) => O::Portrait,
            _ => return None,
        },
    })
}

#[derive(Default)]
struct RelicBonus {
    both: i32,
    faith: i32,
}

fn output_with_theme(
    rules: &CompiledRules,
    city: &City,
    relic: RelicBonus,
    congress: Option<&crate::state::congress::Congress>,
    automatic: impl Fn(Venue) -> bool,
    bonus: impl Fn(WorkKind) -> (Yields, i32),
    mut record: impl FnMut(Venue, i32),
) -> (Yields, i32, i32) {
    let mut religious = 0;
    let mut yields = Yields::ZERO;
    let mut tourism = 0;
    for work in &city.works {
        // A pillaged building loses its modifiers, but its collection remains displayed.
        let venue = work.slot.venue;
        let rows = city.venues.iter().filter(|&&v| v == venue).count() as i32;
        if rows == 0 && matches!(venue,Venue::Building(kind) if !city.has_building(kind)) {
            continue;
        }
        let (mut y, mut t) = work.kind.base_output(work.authorship.map(|a| a.id));
        let (flat, percent) = bonus(work.kind);
        y += flat;
        let mut scale = 100 + percent;
        if work.kind == WorkKind::Relic {
            // Reliquaries and Kandy multiply independently after flat work
            // yields. Only Faith is scaled, rounded down to whole points.
            y.faith = (y.faith / 100 * (100 + relic.both) * (100 + relic.faith) / 10000) * 100;
            scale += relic.both;
        }
        if automatic(work.slot.venue) || themed(rules, city, work.slot.venue) {
            // GetBuildingYieldFromGreatWorks doubles the running yield
            // after each themed row. Tourism scales only once per work.
            let size = capacity(rules, city, venue).max(1);
            for _ in i32::from(work.slot.index / size)..rows.max(1) {
                y += y;
            }
            scale += 100;
        } else if work.kind == WorkKind::Art && duplicate_artist(rules, city, work, None) {
            // Non-unique artist yields use the venue's first slot definition.
            let (culture, tourism) = match (work.slot.venue, collection(rules, work.slot.venue)) {
                (Venue::Wonder(_), Collection::Dedicated(WorkKind::Art)) => (3, 2),
                (Venue::Wonder(_), Collection::Open)
                | (_, Collection::Dedicated(WorkKind::Art)) => (1, 1),
                (Venue::Building(b), Collection::Open) if rules.building(b).palace => (1, 1),
                _ => (0, 0),
            };
            y.culture = culture * 100 + flat.culture;
            // GetBuildingTourismFromGreatWorks skips prohibited objects
            // before remembering creators. Culture still sees every slot.
            if congress.is_none() || duplicate_artist(rules, city, work, congress) {
                t = tourism;
            }
        }
        match heritage(congress, work) {
            Some(true) => scale += 100,
            Some(false) => t = 0,
            None => {}
        }
        t = t * scale / 100;
        record(work.slot.venue, t);
        // GetYieldFromGreatWorks and GetTourismFromGreatWorks query
        // the entire building once per collection row, as does RecordTourism.
        for _ in 0..rows.max(1) {
            yields += y;
        }
        t *= rows.max(1);
        if work.kind == WorkKind::Relic {
            religious += t;
        } else {
            tourism += t;
        }
    }
    (yields, tourism, religious)
}

fn accepts(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    slot: Slot,
    kind: WorkKind,
    art: Option<Artwork>,
) -> bool {
    if let Venue::Wonder(w) = slot.venue
        && s.wonder_city(w) != Some(c.id)
    {
        return false;
    }
    slot.city == c.id
        && slot.index < capacity(r, c, slot.venue)
        && collection(r, slot.venue).accepts(slot.index, kind, art)
}

pub(crate) fn compatible(r: &CompiledRules, s: &GameState, c: &City, slot: Slot, w: &Work) -> bool {
    // Only called on slots obtained from receiving_slots.
    let size = capacity(r, c, slot.venue);
    size != 0
        && accepts(
            r,
            s,
            c,
            Slot {
                index: slot.index % size,
                ..slot
            },
            w.kind,
            art(w),
        )
}

pub(crate) fn vacancy(r: &CompiledRules, s: &GameState, c: &City, work: Work) -> Option<Slot> {
    receiving_slots(r, s, c)
        .find(|&slot| compatible(r, s, c, slot, &work) && !c.works.iter().any(|w| w.slot == slot))
}

/// Uncreated works in definition order, independent of the current
/// venue, movement and ownership of previously displayed works.
pub fn remaining_works(
    s: &GameState,
    person: c6_rules::great_people::IndividualId,
) -> impl Iterator<Item = WorkId> + '_ {
    (0..person.works().len())
        .map(move |ordinal| WorkId {
            person,
            ordinal: ordinal as u8,
        })
        .filter(|id| !s.great_people().created.contains(id))
}

/// XP2 activates the individual at the current plot. The first free
/// compatible slot selects the first unused compatible work, which can
/// skip an earlier artwork when only a religious slot is available.
pub fn creation(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    creator: UnitId,
) -> Option<Work> {
    let unit = s.units().get(creator)?;
    // ActivateGreatPerson spends an action charge instead of creating
    // a work whenever the unit has one.
    if unit.owner != actor || unit.charges > 0 || unit.movement.is_zero() {
        return None;
    }
    if !s.board().is_passable_land(unit.plot) && !s.board().is_navigable_water(unit.plot) {
        return None;
    }
    let person = s.great_people().individual(creator)?;
    let works = person.works();
    if works.is_empty()
        || r.great_people_units[person.definition()?.class as usize] != Some(unit.kind)
    {
        return None;
    }
    if crate::movement::orders::crowded_on_board(r, s, unit) {
        return None;
    }
    let district = s
        .board()
        .district(unit.plot)
        .and_then(|id| s.districts().get(id))
        .filter(|d| d.completed);
    let wonder = s.board().wonder(unit.plot);
    let city = if let Some(kind) = wonder {
        s.wonder_city(kind)?
    } else {
        district?.city
    };
    let c = s.cities().get(city).filter(|c| c.owner == actor)?;
    let turn = s.turn();
    for slot in receiving_slots(r, s, c) {
        let at_plot = match slot.venue {
            Venue::Building(kind) => {
                c.has_building(kind)
                    && district.is_some_and(|d| {
                        let required = r.building(kind).district;
                        c.building_plot(kind).map_or_else(
                            || required == d.kind || r.district(d.kind).replaces == Some(required),
                            |plot| plot == unit.plot,
                        )
                    })
            }
            Venue::Wonder(kind) => wonder == Some(kind),
        };
        if !at_plot {
            continue;
        }
        if c.works.iter().any(|w| w.slot == slot) {
            continue;
        }
        for id in remaining_works(s, person) {
            let object = works[usize::from(id.ordinal)];
            let kind = object.kind();
            let form = if let Object::Art(form) = object {
                Some(form)
            } else {
                None
            };
            if !accepts(
                r,
                s,
                c,
                Slot {
                    index: slot.index % capacity(r, c, slot.venue),
                    ..slot
                },
                kind,
                form,
            ) {
                continue;
            }
            let movable_on = if form.is_some() {
                turn.saturating_add(10)
            } else {
                turn
            };
            return Some(Work {
                authorship: Some(Authorship {
                    id,
                    origin: actor,
                    turn,
                }),
                creator,
                kind,
                slot,
                movable_on,
                relic: None,
                artifact: None,
            });
        }
    }
    None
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
            if creation(rules, state, actor, creator).is_none_or(|work| work.slot != slot) {
                return Err("no compatible creation here");
            }
        }
        Order::Move { from, to } => {
            let source = owned(from)?;
            let dest = owned(to)?;
            if from.index >= capacity(rules, source, from.venue) {
                return Err("unavailable source slot");
            }
            let work = at(state, from).ok_or("no work here")?;
            let status = overview::status(rules, source, work, state.turn());
            if status == MoveStatus::IncompleteMuseum
                || (work.kind == WorkKind::Artifact && !full(rules, dest, to.venue))
            {
                return Err("artifacts require full museums");
            }
            if from == to
                || status != MoveStatus::Available
                || !accepts(rules, state, dest, to, work.kind, art(&work))
            {
                return Err("cannot move this work");
            }
            if at(state, to).is_some_and(|w| {
                overview::status(rules, dest, w, state.turn()) != MoveStatus::Available
                    || !accepts(rules, state, source, from, w.kind, art(&w))
            }) {
                return Err("cannot swap these works");
            }
        }
    }
    Ok(())
}

/// Commit the selected work once for either activation command.
pub(super) fn publish(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    work: Work,
    events: &mut Vec<GameEvent>,
) {
    let creator = work.creator;
    let slot = work.slot;
    let id = work.authorship.unwrap().id;
    world.edit_great_people(|g| g.created.push(id));
    world.edit_works(slot.city, |v| v.push(work));
    report_placement(
        rules,
        world,
        slot,
        events,
        GameEvent::GreatWorkCreated { work },
    );
    super::great_people::activated(rules, world, creator);
    let expended = remaining_works(world.state(), id.person).next().is_none();
    super::great_people::finish_activation(rules, world, creator, expended);
}

/// CheckForThemedBuilding dispatches the boost synchronously. Any
/// Inspiration, dedication or completion precedes the placement report.
pub(super) fn report_placement(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    slot: Slot,
    events: &mut Vec<GameEvent>,
    report: GameEvent,
) {
    inspire_if_themed(rules, world, slot);
    crate::engine::report_progress(world, events);
    events.push(report);
}

pub(crate) fn apply(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    order: Order,
    events: &mut Vec<GameEvent>,
) {
    match order {
        Order::Create { creator, slot } => {
            let actor = world.state().units().get(creator).unwrap().owner;
            let work = creation(rules, world.state(), actor, creator).unwrap();
            debug_assert_eq!(work.slot, slot);
            publish(rules, world, work, events);
        }
        Order::Move { from, to } => {
            let a = at(world.state(), from).unwrap();
            let b = at(world.state(), to);
            world.edit_works(from.city, |v| v.retain(|w| w.slot != from));
            // MOVE_GREAT_WORK checks the source collection while the
            // destination is still empty, even within one building.
            if let Some(b) = b {
                world.edit_works(to.city, |v| v.retain(|w| w.slot != to));
                let work = Work { slot: from, ..b };
                world.edit_works(from.city, |v| v.push(work));
                report_placement(
                    rules,
                    world,
                    from,
                    events,
                    GameEvent::GreatWorkMoved { from: to, work },
                );
            }
            let work = Work { slot: to, ..a };
            world.edit_works(to.city, |v| v.push(work));
            report_placement(
                rules,
                world,
                to,
                events,
                GameEvent::GreatWorkMoved { from, work },
            );
        }
    }
}

/// GetNearestRelicSlot requires a present building and a free slot.
pub(crate) fn relic_slot(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    origin: c6_core::PlotId,
) -> Option<Slot> {
    let mut nearest = None;
    // GetNearestRelicSlot scans the static object-to-building collection
    // in database order, then cities, then the first vacancy. The general
    // ReceiveGreatWork path instead uses the city's collection order.
    let mut best = (u32::MAX, u16::MAX);
    for id in state.players().get(owner)?.cities_in_slot_order() {
        let city = state.cities().get(id)?;
        for slot in receiving_slots(rules, state, city) {
            let venue = slot.venue;
            if at(state, slot).is_some() {
                continue;
            }
            if matches!(venue, Venue::Building(k) if !city.has_building(k)) {
                continue;
            }
            let (order, slots) = match venue {
                Venue::Building(k) => {
                    let b = rules.building(k);
                    (b.collection_index, b.work_slots)
                }
                Venue::Wonder(k) => {
                    let b = rules.wonder(k);
                    (b.collection_index, b.work_slots)
                }
            };
            // Extra Bank slots from a Great Merchant do not register the
            // Bank in the relic object's building collection.
            if !(0..slots).any(|i| collection(rules, venue).accepts(i, WorkKind::Relic, None)) {
                continue;
            }
            let plot = match venue {
                Venue::Building(kind) => city.building_plot(kind).unwrap_or_else(|| {
                    let required = rules.building(kind).district;
                    city.districts
                        .iter()
                        .filter_map(|&d| state.districts().get(d))
                        .find(|d| {
                            d.kind == required || rules.district(d.kind).replaces == Some(required)
                        })
                        .map_or(city.plot, |d| d.plot)
                }),
                Venue::Wonder(kind) => {
                    let Some(&plot) = city
                        .territory
                        .iter()
                        .find(|&&p| state.board().wonder(p) == Some(kind))
                    else {
                        continue;
                    };
                    plot
                }
            };
            let rank = (state.board().geometry().distance(origin, plot), order);
            if rank < best {
                best = rank;
                nearest = Some(Slot {
                    index: slot.index % slots,
                    ..slot
                });
            }
        }
    }
    nearest
}

pub(crate) fn relic(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    creator: UnitId,
    source: crate::state::works::RelicSource,
) {
    let state = world.state();
    // Combat uses the martyr's position. GrantRelic targets the player
    // and searches from the capital even for a remote activating unit.
    let origin = if source == crate::state::works::RelicSource::ReligiousUnit {
        let Some(unit) = state.units().get(creator) else {
            return;
        };
        unit.plot
    } else if let Some(city) = state
        .players()
        .get(owner)
        .and_then(|p| state.cities().get(p.capital))
    {
        city.plot
    } else {
        return;
    };
    let Some(slot) = relic_slot(rules, state, owner, origin) else {
        return;
    };
    let pool = state.available_relics();
    if pool.is_empty() {
        return;
    }
    let draw = world.gameplay_rng().draw_index(pool.count() as usize);
    let relic = pool.iter_ones().nth(draw).unwrap() as u8;
    world.create_relic(slot, relic, creator, source);
    gossip::notify(world, Gossip::Relic(relic), owner, None);
    inspire_if_themed(rules, world, slot);
}

#[test]
fn native_slot_transfer_neither_checks_nor_restarts_the_ui_lock() {
    let (rules, ids) = c6_rules::stock_rules();
    let mut s = crate::world::generate_game(rules, ids, Default::default());
    let mut context = crate::SimRuntime::setup();
    let mut world = s.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let (settler, plot) = world
        .state()
        .units()
        .iter()
        .find_map(|(id, u)| (u.owner == actor && u.kind == ids.settler).then_some((id, u.plot)))
        .unwrap();
    let city = crate::lifecycle::apply_found_city(
        rules,
        ids,
        &mut world,
        actor,
        settler,
        plot,
        "Capital".into(),
    );
    let building = rules
        .buildings
        .iter()
        .find(|b| b.collection == Collection::Dedicated(WorkKind::Art))
        .unwrap()
        .kind;
    world.add_city_building(city, building);
    let from = Slot {
        city,
        venue: Venue::Building(building),
        index: 0,
    };
    let to = Slot {
        city,
        venue: Venue::Building(ids.palace),
        index: 0,
    };
    let turn = world.state().turn();
    let person = c6_rules::great_people::individuals()
        .find(|(_, d)| d.class == c6_rules::GreatPersonClass::Artist)
        .unwrap()
        .0;
    let work = Work {
        authorship: Some(Authorship {
            id: WorkId { person, ordinal: 0 },
            origin: actor,
            turn,
        }),
        kind: WorkKind::Art,
        creator: UnitId::NONE,
        relic: None,
        artifact: None,
        movable_on: turn + 10,
        slot: from,
    };
    world.edit_works(city, |v| v.push(work));
    world.set_turn(turn + 3);
    let order = Order::Move { from, to };
    assert!(validate(rules, world.state(), actor, order).is_err());
    // MOVE_GREAT_WORK itself simply moves the existing work. Only player
    // selection applies CanMoveWorkAtAll, so no timestamp changes here.
    apply(rules, &mut world, order, &mut Vec::new());
    assert_eq!(at(world.state(), to), Some(Work { slot: to, ..work }));
}
