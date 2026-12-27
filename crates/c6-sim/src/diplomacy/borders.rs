//! The near-border requirement belongs to the observer, but the subject's
//! activation invalidates it. Use the observer's army reports as they stood
//! at that signal, including units that have since moved out of sight.
use super::{meetings, statements};
use crate::GameEvent;
use c6_core::{EntityId, PlayerId};
use c6_rules::{CompiledRules, FormationClass, modifier::opinion::Opinion};
use c6_state::{
    GameState, PlayerKind, WorldMut,
    diplomacy::{PromiseKind::Troops, Representation},
};

fn nearby(r: &CompiledRules, s: &GameState, owner: PlayerId, other: PlayerId) -> bool {
    let board = s.board();
    let mut outside = 0;
    let mut home = 0;
    for report in s.players().get(owner).unwrap().espionage.armies() {
        if report.owner != other || report.age > 2 {
            continue;
        }
        let unit = r.unit(report.kind);
        if unit.flags.spy || unit.flags.is_trader || unit.formation == FormationClass::Civilian {
            continue;
        }
        if board
            .geometry()
            .neighborhood(report.plot, 2)
            .any(|plot| board.owner(plot) == Some(owner))
        {
            if board.owner(report.plot) == Some(other) {
                home += 1;
            } else {
                outside += 1;
            }
            if outside + home / 4 >= 3 {
                return true;
            }
        }
    }
    false
}

pub(crate) fn start(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    other: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    for index in 0..w.state().players().slot_count() {
        let owner = PlayerId::from_index(index);
        let s = w.state();
        if owner == other
            || !s
                .players()
                .get(owner)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        {
            continue;
        }
        let mut req = s.diplomacy().requirements(owner, other);
        // NearCultureBorder returns NeverMet for a recent liberator.
        // TestAll discards the requirement on this first such test.
        if req
            .liberated_on
            .is_some_and(|turn| turn > s.turn().saturating_sub(10))
        {
            req.ignore_border = true;
        }
        let near = !req.ignore_border && nearby(r, s, owner, other);
        // Ally invalidates on this same subject signal. It gates the
        // warning, independently of NearCultureBorder's breach check.
        req.near_border = near && !s.diplomacy().get(owner, other).alliance;
        if near {
            let mut status = s.diplomacy().promise(owner, other, Troops);
            if let Some(p) = &mut status.promise
                && !p.expired
                && !p.broken
                && s.turn().saturating_sub(p.turn) > 5
            {
                p.broken = true;
                w.set_promise(owner, other, Troops, status);
            }
        }
        w.set_requirements(owner, other, req);
        refresh(w, owner, other, events);
    }
}

/// Recheck the cached spatial requirement after peace or first contact.
pub(crate) fn treaties(w: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    for index in 0..w.state().diplomacy().tracked_pairs().len() {
        let (a, b, req) = w.state().diplomacy().tracked_pairs()[index];
        if req.near_border && !req.border_applied {
            refresh(w, a, b, events);
        }
    }
}

fn refresh(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, events: &mut Vec<GameEvent>) {
    let s = w.state();
    let d = s.diplomacy();
    let mut req = d.requirements(owner, other);
    let rel = d.get(owner, other);
    let met = req.near_border && rel.met && !rel.at_war;
    if req.border_applied == met {
        return;
    }
    req.border_applied = met;
    // DiplomacySimpleEffect only sends a warning when Apply lowers the
    // value. The throttle is consumed even if RequestSession fails.
    let send = met
        && d.opinion(owner, other, Opinion::NearBorder).value > Opinion::NearBorder.def().amount
        && statements::partners(s, owner, other)
        && s.players().get(owner).unwrap().human_difficulty.is_none()
        && (req.warned_on == 0 || s.turn().saturating_sub(req.warned_on) > 20);
    if send {
        req.warned_on = s.turn();
    }
    w.set_requirements(owner, other, req);
    w.set_border_requirement(owner, other, met);
    if send && !session_open(w.state(), owner, other) {
        statements::request(Troops, w, owner, other, events);
    }
}

fn session_open(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    let d = s.diplomacy();
    meetings::busy(s, a, b)
        || d.deals()
            .iter()
            .any(|deal| !deal.active && deal.between(a, b))
        || [(a, b), (b, a)].into_iter().any(|(owner, other)| {
            matches!(
                d.get(owner, other).representation,
                Representation::Proposed(_)
            ) || d
                .warnings()
                .iter()
                .any(|&(x, y, _, status)| (x, y) == (owner, other) && status.requested)
        })
}

pub(crate) fn close(w: &mut WorldMut<'_>, defeated: Option<PlayerId>) {
    for i in (0..w.state().diplomacy().warnings().len()).rev() {
        let (a, b, kind, mut status) = w.state().diplomacy().warnings()[i];
        if kind == Troops && status.requested && defeated.is_none_or(|id| id == a || id == b) {
            status.requested = false;
            w.set_promise(a, b, kind, status);
        }
    }
}
