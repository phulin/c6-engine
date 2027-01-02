//! Directional statements. The requester owns both the record of an incursion
//! and the right to claim retribution when a promise is broken.
use crate::WorldMut;
use crate::state::{
    City, GameState, PlayerKind,
    diplomacy::{GrievanceReason, Promise},
};
use c6_core::{CityId, EntityId, PlayerId, ReligionId};
use c6_rules::modifier::opinion::Opinion;

pub(super) fn partners(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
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
    if !partners(s, a, b) || super::sessions::busy(s, a, b) {
        return false;
    }
    let rel = s.diplomacy().get(a, b);
    !rel.friendship
        && !rel.alliance
        && rel.history.denounced_on.is_none()
        && s.diplomacy().get(b, a).history.denounced_on.is_none()
}

pub(crate) fn denounce(w: &mut WorldMut<'_>, actor: PlayerId, target: PlayerId) {
    let mut h = w.state().diplomacy().get(actor, target).history;
    h.denounced_on = Some(w.state().turn());
    w.set_diplomatic_history(actor, target, h);
    w.record_grievances(actor, target, 25, GrievanceReason::Denounced);
    use super::intelligence::gossip::{Gossip, notify};
    notify(w, Gossip::Denounced, actor, Some(target));
}

use crate::state::diplomacy::{PromiseKind, PromiseStatus};
const FAVOR: i32 = 30;
pub fn can_request(s: &GameState, a: PlayerId, b: PlayerId, kind: PromiseKind) -> bool {
    if kind == PromiseKind::Troops
        || !partners(s, a, b)
        || super::sessions::busy(s, a, b)
        || s.players().get(a).unwrap().diplomatic_favor < FAVOR
    {
        return false;
    }
    let h = s.diplomacy().promise(a, b, kind);
    !h.requested
        && h.incursion.is_some_and(|turn| {
            s.turn().saturating_sub(turn) <= 50 && h.promise.is_none_or(|p| turn > p.turn)
        })
}
pub fn can_answer(s: &GameState, actor: PlayerId, requester: PlayerId, kind: PromiseKind) -> bool {
    partners(s, actor, requester) && s.diplomacy().promise(requester, actor, kind).requested
}

pub(crate) fn request(
    kind: PromiseKind,
    w: &mut WorldMut<'_>,
    requester: PlayerId,
    target: PlayerId,
) {
    let mut h = w.state().diplomacy().promise(requester, target, kind);
    h.requested = true;
    if kind != PromiseKind::Troops {
        w.change_diplomatic_favor(requester, -FAVOR);
    }
    w.set_promise(requester, target, kind, h);
}

pub(crate) fn answer(
    kind: PromiseKind,
    w: &mut WorldMut<'_>,
    target: PlayerId,
    requester: PlayerId,
    accepted: bool,
) {
    // SetPromise::Process calls MakePromise on the AI that sent the
    // warning. Clear its active operations on the other player's plots.
    if accepted && kind == PromiseKind::Espionage {
        let sender = w.players().get(requester).unwrap();
        if sender.human_difficulty.is_none() {
            for i in 0..sender.espionage.spies.len() {
                if let Some(agent) = w.players().get(requester).unwrap().espionage.spies[i]
                    && agent.on_map()
                    && agent
                        .station
                        .is_some_and(|s| s.owner == target && s.assignment.is_some())
                {
                    w.set_spy_assignment(requester, i, None);
                }
            }
        }
    }
    let mut h = w.state().diplomacy().promise(requester, target, kind);
    h.requested = false;
    let prior = h.promise.filter(|p| !p.expired);
    h.promise = Some(Promise {
        turn: w.state().turn(),
        accepted,
        broken: prior.is_some_and(|p| p.broken),
        reported: prior.is_some_and(|p| p.reported),
        repeat_pending: prior.is_some_and(|p| p.repeat_pending),
        expired: false,
    });
    if kind == PromiseKind::Troops {
        if !accepted {
            let mut req = w.state().diplomacy().requirements(requester, target);
            req.ignored_pledges += 1;
            w.set_requirements(requester, target, req);
        }
    } else {
        if !accepted {
            w.record_grievances(target, requester, 25, GrievanceReason::PromiseRefused);
        }
        w.change_diplomatic_favor(if accepted { target } else { requester }, FAVOR);
    }
    w.set_promise(requester, target, kind, h);
}

pub(crate) fn majority(city: &City) -> (Option<ReligionId>, u16) {
    let id = city.majority_religion();
    (id, city.followers(id.unwrap_or(ReligionId::NONE)))
}

/// Direct spreads and combat pressure removal carry a responsible player.
pub(crate) fn active_spread(
    w: &mut WorldMut<'_>,
    city: CityId,
    actor: PlayerId,
    before: (Option<ReligionId>, u16),
) {
    let city = w.state().cities().get(city).unwrap();
    let victim = city.owner;
    let plot = city.plot;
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

    let mut history = w.state().diplomacy().get(victim, actor).history;
    history.converted_on = Some(w.state().turn());
    w.set_diplomatic_history(victim, actor, history);
    super::agendas::religious::converted(w, victim, actor, plot);
    incursion(w, victim, actor, PromiseKind::Conversion);
}

/// AI primary regions accumulate at founding. They survive city transfers.
/// Region zero represents water or an unassigned plot. Small islands count.
pub(crate) fn founded(w: &mut WorldMut<'_>, actor: PlayerId, plot: c6_core::PlotId, capital: bool) {
    let Some(region) = register_regions(w, actor, plot) else {
        return;
    };
    if capital {
        return;
    }
    for i in 0..w.state().players().slot_count() {
        let viewer = PlayerId::from_index(i);
        let s = w.state();
        if viewer == actor
            || s.is_at_war(viewer, actor)
            || s.diplomacy().get(viewer, actor).alliance
        {
            continue;
        }
        if s.players().get(viewer).is_some_and(|p| {
            p.alive
                && p.primary_regions.contains(&region)
                && p.cities.iter().any(|&id| {
                    s.cities()
                        .get(id)
                        .is_some_and(|c| s.board().geometry().distance(c.plot, plot) <= 8)
                })
        }) {
            incursion(w, viewer, actor, PromiseKind::Settlement);
        }
    }
}

pub(crate) fn detected(w: &mut WorldMut<'_>, host: PlayerId, agent: PlayerId) {
    if !w.state().is_at_war(host, agent) {
        incursion(w, host, agent, PromiseKind::Espionage);
    }
}

pub(crate) fn incursion(
    w: &mut WorldMut<'_>,
    victim: PlayerId,
    actor: PlayerId,
    kind: PromiseKind,
) {
    let mut h = w.state().diplomacy().promise(victim, actor, kind);
    let turn = w.state().turn();
    h.incursion = Some(turn);
    w.record_incursion(victim, actor, kind);
    if kind == PromiseKind::Espionage && turn > 0 {
        super::opinion::incident(w, victim, actor, Opinion::Espionage);
    }
    // EspionageIntrusionDetected handles OnSpyDetected for the standard
    // major leader trait against COLLECTION_MAJOR_PLAYERS. The incursion
    // itself is recorded even if this requirement has no matching subject.
    let checks_promise = kind != PromiseKind::Espionage
        || [victim, actor].into_iter().all(|id| {
            w.state()
                .players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        });
    if checks_promise
        && let Some(p) = &mut h.promise
        && !p.expired
        && turn > p.turn
    {
        let points = if !p.accepted {
            p.repeat_pending = true;
            25
        } else if p.broken {
            50
        } else {
            100
        };
        p.broken = true;
        w.record_grievances(
            actor,
            victim,
            points,
            if p.accepted {
                GrievanceReason::PromiseBroken
            } else {
                GrievanceReason::BehaviorContinued
            },
        );
    }
    w.set_promise(victim, actor, kind, h);
    // A conversion or a discovered spy can prompt a warning during the
    // other player's action, before the next ordinary diplomatic review.
    if matches!(kind, PromiseKind::Conversion | PromiseKind::Espionage) {
        w.react(victim, crate::runtime::Signal::ReviewPromises);
    }
}

fn process(
    w: &mut WorldMut<'_>,
    requester: PlayerId,
    target: PlayerId,
    kind: PromiseKind,
    mut status: PromiseStatus,
) {
    let Some(p) = &mut status.promise else {
        return;
    };
    if p.expired {
        return;
    }
    let turn = w.state().turn();
    p.expired = turn.saturating_sub(p.turn) >= 30;
    if p.accepted && p.broken && !p.reported {
        p.reported = true;
        if kind == PromiseKind::Troops {
            super::opinion::incident(w, requester, target, Opinion::BrokenPledge);
        } else {
            let mut h = w.state().diplomacy().get(requester, target).history;
            h.broken_promise_on = Some(turn);
            w.set_diplomatic_history(requester, target, h);
        }
    } else if p.repeat_pending {
        p.repeat_pending = false;
    } else if !p.expired {
        return;
    } else if p.accepted && !p.broken {
        if kind == PromiseKind::Troops {
            super::opinion::incident(w, requester, target, Opinion::KeptPledge);
        }
    }
    w.set_promise(requester, target, kind, status);
}

// Diplomatic::OnHasMet evaluates both sides immediately. A settlement
// may have triggered an incursion before the two leaders ever met.
pub(crate) fn met(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    if !partners(w.state(), a, b) {
        return;
    }
    let (first, second) = (a.min(b), a.max(b));
    for (owner, other) in [(first, second), (second, first)] {
        if w.state()
            .diplomacy()
            .warnings()
            .iter()
            .any(|&(from, to, _, status)| {
                from == owner && to == other && status.incursion.is_some()
            })
        {
            w.react(owner, crate::runtime::Signal::ReviewPromises);
        }
    }
}

pub(crate) fn start(w: &mut WorldMut<'_>, requester: PlayerId) {
    let turn = w.state().turn();
    for i in 0..w.state().diplomacy().warnings().len() {
        let (owner, target, kind, status) = w.state().diplomacy().warnings()[i];
        if owner == requester {
            process(w, owner, target, kind, status);
        }
    }
    w.expire_incursions(requester);
    // Purging the last incursion can remove a record. Work backwards so
    // later rows are never visited twice.
    for i in (0..w.state().diplomacy().warnings().len()).rev() {
        let (owner, target, kind, mut status) = w.state().diplomacy().warnings()[i];
        if owner != requester {
            continue;
        }
        if status
            .incursion
            .is_some_and(|start| turn.saturating_sub(start) > 50)
        {
            status.incursion = None;
            w.set_promise(owner, target, kind, status);
        }
    }
    if w.state()
        .diplomacy()
        .warnings()
        .iter()
        .any(|&(owner, _, _, status)| owner == requester && status.incursion.is_some())
    {
        w.react(requester, crate::runtime::Signal::ReviewPromises);
    }
}

pub(crate) fn settle(w: &mut WorldMut<'_>, requester: PlayerId) {
    let turn = w.state().turn();
    for i in w
        .state()
        .diplomacy()
        .statement_targets(requester)
        .iter_ones()
    {
        let target = PlayerId::from_index(i);
        let mut req = w.state().diplomacy().requirements(requester, target);
        if req.ignored_pledges != 0 {
            for _ in 0..req.ignored_pledges {
                super::opinion::incident(w, requester, target, Opinion::NoPledge);
            }
            req.ignored_pledges = 0;
            w.set_requirements(requester, target, req);
        }
        let previous = w.state().diplomacy().get(requester, target).history;
        let mut h = previous;
        Opinion::Demand
            .def()
            .recover(&mut h.demands.value, &mut h.demands.turns_since_change);
        if h.denounced_on.is_some_and(|start| {
            turn.saturating_sub(start) > w.state().game_speed().half(30) as u32
        }) {
            h.denounced_on = None;
        }
        if h != previous {
            w.set_diplomatic_history(requester, target, h);
        }
    }
    w.advance_opinions(requester);
}

pub(crate) fn destroyed(w: &mut WorldMut<'_>, target: PlayerId) {
    w.clear_incursions_by(target);
    for i in (0..w.state().diplomacy().warnings().len()).rev() {
        let (owner, other, kind, _) = w.state().diplomacy().warnings()[i];
        if other == target {
            w.set_promise(owner, target, kind, PromiseStatus::default());
        }
    }
}

pub(crate) fn register_regions(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: c6_core::PlotId,
) -> Option<u16> {
    let board = w.state().board();
    let regions = board.camp_regions();
    let region = *regions.get(plot.index()).filter(|&&r| r != 0)?;
    let mut additions = [0; 37];
    let mut n = 0;
    let existing = &w.state().players().get(actor).unwrap().primary_regions;
    for p in board.geometry().neighborhood(plot, 3) {
        let id = regions[p.index()];
        if id != 0 && !existing.contains(&id) && !additions[..n].contains(&id) {
            additions[n] = id;
            n += 1;
        }
    }
    if n != 0 {
        w.add_primary_regions(actor, &additions[..n]);
    }
    Some(region)
}
