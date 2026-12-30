//! City-specific XP2 grievances, measured at disposition and replayed on cession.
use crate::WorldMut;
use crate::state::{
    City, GameState, PlayerKind,
    diplomacy::{CitySettlement, CityTerm, GrievanceReason, Terms, WarCause},
};
use crate::{
    GameEvent,
    lifecycle::{self, ownership},
};
use c6_core::{CityId, EntityId, PlayerId};
use c6_rules::{CompiledRules, Era};

fn share(s: &GameState, holder: PlayerId, causer: PlayerId) -> i32 {
    let d = s.diplomacy();
    d.get(causer, holder).grievances - d.get(holder, causer).grievances
}

fn base_charge(s: &GameState, c: &City, cause: WarCause, raze: bool) -> i32 {
    use WarCause::*;
    let original = c.original_owner;
    let friend = s.diplomacy().get(c.owner, original);
    let (keep, destroy) = match cause {
        Surprise => (150, 450),
        Holy => (50, 50),
        Reconquest if c.owner == original => (0, 0),
        Liberation if c.owner == original && (friend.friendship || friend.alliance) => (100, 600),
        Colonial => (50, 300),
        Territorial => (75, 150),
        GoldenAge => (25, 300),
        Retribution => (50, 200),
        Ideological => (50, 150),
        Emergency
            if !raze
                && c.owner == original
                && c.owner_before_occupation.is_some_and(|target| {
                    s.congress().emergencies.iter().any(|e| {
                        e.key.target == target
                            && e.score(c.owner).is_some()
                            && e.stage.current(e.start, e.end, s.turn())
                    })
                }) =>
        {
            (0, 0)
        }
        DefensivePact | Suzerain(_) if !raze && c.owner == original => (0, 0),
        Emergency | Formal | Protectorate | Reconquest | Liberation | DefensivePact
        | Suzerain(_) => (100, 300),
    };
    let points = if raze { destroy } else { keep } * 50 / 100;
    let (sum, n) = s
        .cities()
        .iter()
        .filter(|(_, city)| {
            s.players()
                .get(city.owner)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
        .fold((0i64, 0i64), |(sum, n), (_, city)| {
            (sum + i64::from(city.population), n + 1)
        });
    let average = sum / n.max(1);
    let size = i64::from(c.population);
    if size < average {
        points - ((average - size) * i64::from(points) / average) as i32
    } else {
        points
    }
}

/// The game applies a different percentage to a last-city conquest. The
/// ordinary capture award is halved before rounding down the size discount.
pub(crate) fn capture(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: CityId,
    previous: PlayerId,
    raze: bool,
) {
    let city_owner = w.state().cities().get(id).unwrap().owner;
    let turn = w.state().turn();
    let old = w.state().players().get(previous).unwrap();
    let last = !lifecycle::survives(rules, w.state(), old);
    // OnCityOccupied stamps every diplomacy listener before checking
    // contact. OnLastCityOccupied and OnCityRazed stamp only the captor.
    if raze || last || old.kind == PlayerKind::FreeCities {
        w.player_mut(city_owner)
            .unwrap()
            .set_city_captured_turn(Some(turn));
    } else {
        for i in 0..w.state().players().slot_count() {
            if let Some(mut p) = w.player_mut(PlayerId::from_index(i)) {
                p.set_city_captured_turn(Some(turn));
            }
        }
    }
    let s = w.state();
    let city = s.cities().get(id).unwrap();
    let actor = city.owner;
    let old = s.players().get(previous).unwrap();
    if old.kind == PlayerKind::FreeCities || actor == previous {
        return;
    }
    let minor = old.kind == PlayerKind::CityState;
    let d = s.diplomacy();
    let cause = d.war_cause(actor, previous);
    let base = if minor && (raze || last || cause.is_none()) {
        if raze { 100 } else { 50 }
    } else if last && !raze {
        base_charge(s, city, WarCause::Surprise, false) * 2
    } else {
        base_charge(s, city, cause.unwrap_or(WarCause::Surprise), raze)
    };
    if base == 0 {
        return;
    }
    // The first live joint-war partner is exempt from a last major
    // city occupation. Joining an existing war does not create this link.
    let partner = if last && !minor && !raze {
        s.players().iter().find_map(|(id, p)| {
            (p.alive
                && id != actor
                && id != previous
                && d.joint_war_target(actor, id) == Some(previous))
            .then_some(id)
        })
    } else {
        None
    };
    let mut ledger = Vec::new();
    // Elimination leaves the diplomacy listener and contacts intact.
    // Charging the victim can exhaust a defensive surplus before a
    // later ally reads the balance.
    for i in 0..w.state().players().slot_count() {
        let observer = PlayerId::from_index(i);
        let s = w.state();
        let Some(p) = s.players().get(observer) else {
            continue;
        };
        let d = s.diplomacy();
        if (p.kind != PlayerKind::Major && !(minor && raze))
            || actor == observer
            || !d.has_met(observer, actor)
            || Some(observer) == partner
        {
            continue;
        }
        let rel = d.get(observer, previous);
        let amount = if minor && (raze || last) {
            if !raze && !rel.met {
                continue;
            }
            base
        } else if last && !raze {
            let reduction = if rel.at_war {
                40
            } else if rel.history.denounced_on.is_some()
                || d.get(previous, observer).history.denounced_on.is_some()
            {
                20
            } else {
                0
            };
            base - base * reduction / 100
        } else if observer == previous || last {
            base
        } else {
            let portion = if share(s, actor, previous) > 0 {
                base * 25 / 100
            } else {
                base
            };
            if rel.alliance {
                portion * 50 / 100
            } else if rel.friendship {
                portion * 25 / 100
            } else {
                0
            }
        };
        if amount <= 0 {
            continue;
        }
        if !raze && !(minor && last) {
            ledger.push((observer, amount));
        }
        use GrievanceReason::*;
        let name = w.state().cities().get(id).unwrap().name.clone();
        let reason = match (raze, minor, last) {
            (true, true, _) => CityStateRazed(name),
            (true, false, _) => CityRazed(name),
            (false, true, true) => CityStateConquered(name),
            (false, false, true) => LastCityOccupied(name),
            _ => CityOccupied(name),
        };
        w.record_grievances(actor, observer, amount, reason);
    }
    if !ledger.is_empty() {
        w.edit_city(id, |c| c.occupation_grievances = ledger);
    }
}

/// Cession repeats the original charge even if the diplomatic relationship
/// has since changed. It is not part of an unconditional peace declaration.
pub(crate) fn cede(w: &mut WorldMut<'_>, city: CityId) {
    let c = w.state().cities().get(city).unwrap();
    let owner = c.owner;
    for i in 0..c.occupation_grievances.len() {
        let (observer, amount) = w.state().cities().get(city).unwrap().occupation_grievances[i];
        if w.state()
            .players()
            .get(observer)
            .is_some_and(|p| p.kind == PlayerKind::Major)
            && w.state().diplomacy().has_met(owner, observer)
        {
            let name = w.state().cities().get(city).unwrap().name.clone();
            w.record_grievances(owner, observer, amount, GrievanceReason::CityCeded(name));
        }
    }
}

pub(crate) fn liberate(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, actor: PlayerId) {
    let c = w.state().cities().get(city).unwrap();
    let recipient = c.owner;
    let minor = w.state().players().get(recipient).unwrap().kind == PlayerKind::CityState;
    let restore_envoys = minor && c.is_original_capital && recipient == c.original_owner;
    let foreign = c.original_owner != actor;
    super::congress::emergency::hostile::liberated(w, c.plot);
    let turn = w.state().turn();
    w.player_mut(actor)
        .unwrap()
        .set_city_liberated_turn(Some(turn));
    if foreign {
        let revive = !minor && w.state().players().get(recipient).unwrap().cities.len() == 1;
        let mut liberator = w.player_mut(actor).unwrap();
        liberator.change_diplomatic_favor(100);
        if revive && !liberator.revived_players.contains(recipient.index()) {
            liberator.revived_players_mut().insert(recipient.index());
            liberator.change_diplomatic_favor(200);
        }
    }
    for i in 0..w.state().players().slot_count() {
        let observer = PlayerId::from_index(i);
        if restore_envoys && w.state().diplomacy().get(observer, recipient).envoys_sent != 0 {
            let before = super::influence::Influence::before(w.state(), recipient, observer);
            w.debit_envoys(observer, recipient, u16::MAX);
            before.resolve(rules, w, observer);
        }
        if observer != actor && w.state().diplomacy().has_met(observer, actor) {
            let name = w.state().cities().get(city).unwrap().name.clone();
            w.record_grievances(actor, observer, 32, GrievanceReason::CityLiberated(name));
        }
    }
    if restore_envoys {
        let count = match w.state().world_era() {
            Era::Ancient => 2,
            Era::Classical | Era::Medieval => 3,
            Era::Renaissance | Era::Industrial => 6,
            Era::Modern | Era::Atomic | Era::Information | Era::Future => 9,
        };
        super::influence::grant(rules, w, actor, recipient, count);
        super::war::peace_on_liberation(rules, w, recipient, actor);
    }
}

fn occupied_by(c: &City, a: PlayerId, b: PlayerId) -> bool {
    c.occupied
        && ((c.owner == a && c.owner_before_occupation == Some(b))
            || (c.owner == b && c.owner_before_occupation == Some(a)))
}

/// Default city items attached to a negotiated peace in both directions.
pub fn peace_terms(s: &GameState, a: PlayerId, b: PlayerId) -> Option<Terms> {
    super::can_make_peace(s, a, b).ok()?;
    if s.players().get(b)?.kind != PlayerKind::Major {
        return None;
    }
    // Agreements::MakeAssociated walks each occupier's local city
    // list, starting with the initiator. Capture can recycle a city slot.
    let cities = [a, b]
        .into_iter()
        .flat_map(|owner| s.players().get(owner).unwrap().cities_in_slot_order())
        .filter_map(|id| {
            let c = s.cities().get(id)?;
            occupied_by(c, a, b).then_some(CityTerm {
                city: id,
                occupier: c.owner,
                settlement: CitySettlement::Cede,
            })
        })
        .collect();
    Some(Terms {
        peace: Some(cities),
        ..Default::default()
    })
}

pub(super) fn validate_terms(
    s: &GameState,
    a: PlayerId,
    b: PlayerId,
    items: &[CityTerm],
) -> Result<(), &'static str> {
    super::war::peace_eligible(s, a, b)?;
    if items.len()
        != s.cities()
            .iter()
            .filter(|(_, c)| occupied_by(c, a, b))
            .count()
    {
        return Err("peace requires one term for each occupation");
    }
    for (i, item) in items.iter().enumerate() {
        if items[..i].iter().any(|prior| prior.city == item.city) {
            return Err("duplicate city in peace terms");
        }
        if !s
            .cities()
            .get(item.city)
            .is_some_and(|c| c.owner == item.occupier && occupied_by(c, a, b))
        {
            return Err("occupation changed");
        }
    }
    Ok(())
}

pub(super) fn settle(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    items: &[CityTerm],
    events: &mut Vec<GameEvent>,
) {
    for &term in items {
        let former_owner = if a == term.occupier { b } else { a };
        let id = term.city;
        match term.settlement {
            CitySettlement::Cede => cede(w, id),
            CitySettlement::Return => {
                exchange(rules, w, id, term.occupier, former_owner);
            }
        }
        events.push(GameEvent::CitySettled { term, former_owner });
    }
}

pub(super) fn exchange(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: c6_core::CityId,
    from: PlayerId,
    to: PlayerId,
) {
    let city = w.state().cities().get(id).unwrap();
    // A transfer by the founder who also held the city before any
    // occupation needs no decision. Otherwise the recipient may choose
    // liberation, including on a later activation.
    let decision =
        city.original_owner != from || city.owner_before_occupation.unwrap_or(from) != from;
    let ledger = city.occupation_grievances.clone();
    let loyalty = city.loyalty_q8();
    ownership::transfer(rules, w, id, to, 100);
    w.edit_city(id, |c| {
        c.set_loyalty_q8(loyalty);
        c.owner_before_occupation = Some(to);
        c.identity.gifted_from = decision.then_some(from);
    });
    super::loyalty::refresh_trend(rules, w, id);
    crate::movement::borders::transferred(rules, w, id, false);
    for (observer, amount) in ledger {
        if w.state().players().get(observer).is_some_and(|p| p.alive)
            && w.state().diplomacy().has_met(observer, from)
        {
            let name = w.state().cities().get(id).unwrap().name.clone();
            w.record_grievances(from, observer, amount, GrievanceReason::CityReturned(name));
        }
    }
}
