//! Directional statements. The requester owns both the record of an incursion
//! and the right to claim retribution when a promise is broken.
use crate::GameEvent;
use c6_core::{CityId, EntityId, PlayerId, ReligionId};
use c6_state::{City, GameState, PlayerKind, WorldMut, diplomacy::Promise};

fn partners(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    a != b
        && [a, b].into_iter().all(|id| {
            s.players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
        && s.diplomacy().has_met(a, b)
        && !s.is_at_war(a, b)
}

pub fn can_denounce(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    if !partners(s, a, b) {
        return false;
    }
    let rel = s.diplomacy().get(a, b);
    !rel.friendship
        && !rel.alliance
        && rel.history.denounced_on.is_none()
        && s.diplomacy().get(b, a).history.denounced_on.is_none()
}

pub(crate) fn denounce(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    target: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    let mut h = w.state().diplomacy().get(actor, target).history;
    h.denounced_on = Some(w.state().turn());
    w.set_diplomatic_history(actor, target, h);
    w.add_grievances(actor, target, 25);
    events.push(GameEvent::Denounced { actor, target });
}

const FAVOR: i32 = 30;
pub fn can_request(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    if !partners(s, a, b) || s.players().get(a).unwrap().diplomatic_favor < FAVOR {
        return false;
    }
    let h = s.diplomacy().get(a, b).history;
    !h.conversion_request
        && h.converted_on.is_some_and(|turn| {
            s.turn().saturating_sub(turn) <= 50
                && h.conversion_promise.is_none_or(|p| turn > p.turn)
        })
}

pub fn can_answer(s: &GameState, actor: PlayerId, requester: PlayerId) -> bool {
    partners(s, actor, requester)
        && s.diplomacy()
            .get(requester, actor)
            .history
            .conversion_request
}

pub(crate) fn request(
    w: &mut WorldMut<'_>,
    requester: PlayerId,
    target: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    let mut h = w.state().diplomacy().get(requester, target).history;
    h.conversion_request = true;
    w.player_mut(requester).unwrap().diplomatic_favor -= FAVOR;
    w.set_diplomatic_history(requester, target, h);
    events.push(GameEvent::ConversionPromiseRequested { requester, target });
}

pub(crate) fn answer(
    w: &mut WorldMut<'_>,
    target: PlayerId,
    requester: PlayerId,
    accepted: bool,
    events: &mut Vec<GameEvent>,
) {
    let mut h = w.state().diplomacy().get(requester, target).history;
    h.conversion_request = false;
    let prior = h.conversion_promise.filter(|p| !p.expired);
    h.conversion_promise = Some(Promise {
        turn: w.state().turn(),
        accepted,
        broken: prior.is_some_and(|p| p.broken),
        reported: prior.is_some_and(|p| p.reported),
        expired: false,
    });
    if !accepted {
        w.add_grievances(target, requester, 25);
    }
    w.player_mut(if accepted { target } else { requester })
        .unwrap()
        .diplomatic_favor += FAVOR;
    w.set_diplomatic_history(requester, target, h);
    events.push(GameEvent::ConversionPromiseAnswered {
        requester,
        target,
        accepted,
    });
}

pub(crate) fn majority(city: &City) -> (Option<ReligionId>, u16) {
    let id = city.majority_religion();
    (id, city.followers(id.unwrap_or(ReligionId::NONE)))
}

/// Called by the spread operation only. Passive pressure has no responsible player.
pub(crate) fn active_spread(
    w: &mut WorldMut<'_>,
    city: CityId,
    actor: PlayerId,
    before: (Option<ReligionId>, u16),
) {
    let city = w.state().cities().get(city).unwrap();
    let victim = city.owner;
    let after = majority(city);
    if victim == actor
        || after == before
        || w.state()
            .players()
            .get(victim)
            .and_then(|p| p.religion)
            .is_none_or(|faith| Some(faith) == after.0)
    {
        return;
    }
    let mut h = w.state().diplomacy().get(victim, actor).history;
    let turn = w.state().turn();
    h.converted_on = Some(turn);
    if let Some(p) = &mut h.conversion_promise
        && !p.expired
        && turn > p.turn
    {
        let points = if !p.accepted {
            25
        } else if p.broken {
            50
        } else {
            100
        };
        p.broken = true;
        w.add_grievances(actor, victim, points);
    }
    w.set_diplomatic_history(victim, actor, h);
}

pub(crate) fn settle(w: &mut WorldMut<'_>, requester: PlayerId, events: &mut Vec<GameEvent>) {
    let turn = w.state().turn();
    for i in 0..w.state().players().slot_count() {
        let target = PlayerId::from_index(i);
        let original = w.state().diplomacy().get(requester, target).history;
        let mut h = original;
        if h.denounced_on
            .is_some_and(|start| turn.saturating_sub(start) > 30)
        {
            h.denounced_on = None;
        }
        if let Some(p) = &mut h.conversion_promise
            && !p.expired
        {
            if p.accepted && p.broken && !p.reported {
                p.reported = true;
                h.broken_promise_on = Some(turn);
                events.push(GameEvent::ConversionPromiseBroken { requester, target });
            }
            p.expired = turn.saturating_sub(p.turn) >= 30;
        }
        if original != h {
            w.set_diplomatic_history(requester, target, h);
        }
    }
}
