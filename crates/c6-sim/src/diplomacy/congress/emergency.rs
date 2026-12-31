//! Targeted discussions interrupt the regular Congress schedule. Qualification
//! records the contacts at the incident, then rechecks invitees at the session.
pub(crate) mod hostile;
use super::major;
use crate::WorldMut;
use crate::state::diplomacy::WarCause;
use crate::state::{
    GameState,
    congress::{Emergency, EmergencyKey, EmergencyKind as Kind, Entrant, Issue, Stage, Vote},
};
use c6_core::PlotId;
use c6_core::{EntityId, PlayerId};
use c6_rules::Era;

fn invitees(s: &GameState, key: EmergencyKey, objective: Option<PlotId>) -> Vec<Entrant> {
    s.players()
        .iter()
        .filter_map(|(id, _)| {
            (id != key.target
                && major(s, id)
                && s.diplomacy().has_met(id, key.target)
                && hostile::invited(s, key, id, objective))
            .then_some(Entrant {
                player: id,
                score: 0,
            })
        })
        .collect()
}

fn qualify(
    w: &mut WorldMut<'_>,
    key: EmergencyKey,
    objective: Option<PlotId>,
    victim: Option<PlayerId>,
) {
    let s = w.state();
    if !major(s, key.target) || s.congress().emergency(key).is_some() {
        return;
    }
    let entrants = invitees(s, key, objective);
    // XP2 StartEmergency requires more than one member. HasMet(self)
    // is false even for aid, so the target's vote never qualifies a Duel.
    if entrants.len() < 2 {
        return;
    }
    let start = s.turn();
    w.propose_emergency(Emergency {
        key,
        entrants,
        objective,
        victim,
        progress: 0,
        forced_failure: false,
        success: false,
        start,
        end: 0,
        stage: Stage::Proposed,
    });
}

pub(crate) fn disaster(w: &mut WorldMut<'_>, target: PlayerId, damage_halves: u32) {
    if damage_halves >= 8 {
        qualify(
            w,
            EmergencyKey {
                kind: Kind::DisasterAid,
                target,
            },
            None,
            None,
        );
    }
}

pub(crate) fn war(w: &mut WorldMut<'_>, aggressor: PlayerId, target: PlayerId, cause: WarCause) {
    if !matches!(
        cause,
        WarCause::DefensivePact | WarCause::Emergency | WarCause::Suzerain(_)
    ) && w.state().diplomacy().get(aggressor, target).alliance_points
        >= w.state().game_speed().adjust(320)
    {
        qualify(
            w,
            EmergencyKey {
                kind: Kind::Betrayal,
                target: aggressor,
            },
            None,
            Some(target),
        );
    }
    let s = w.state();
    let d = s.diplomacy();
    if major(s, aggressor)
        && d.get(aggressor, target)
            .grievances
            .saturating_sub(d.get(target, aggressor).grievances)
            >= 200
    {
        qualify(
            w,
            EmergencyKey {
                kind: Kind::MilitaryAid,
                target,
            },
            None,
            None,
        );
    }
}

/// CanCallSpecialSession uses the raw parameter. The cache's countdown
/// scales with speed and may show zero while the operation is still locked.
pub fn can_call(s: &GameState) -> bool {
    s.world_era() >= Era::Medieval
        && s.congress()
            .last_special_session
            .map_or(s.turn() >= 15, |last| {
                last == s.turn() || s.turn().saturating_sub(last) > 15
            })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restriction {
    SessionUnavailable,
    AlreadyProposed,
}

pub fn options(
    s: &GameState,
    actor: PlayerId,
) -> impl Iterator<Item = (EmergencyKey, Option<Restriction>)> + '_ {
    let c = s.congress();
    let open = can_call(s);
    c.emergencies
        .iter()
        .filter(move |e| {
            major(s, actor)
                && c.agenda.is_empty()
                && major(s, e.key.target)
                && e.stage == Stage::Proposed
                && hostile::valid(s, e)
                && if e.key.kind.aid() {
                    e.key.target == actor
                } else {
                    e.key.target != actor
                        && s.diplomacy().has_met(actor, e.key.target)
                        && e.score(actor).is_some()
                }
        })
        .map(move |e| {
            let restriction = if !open {
                Some(Restriction::SessionUnavailable)
            } else if c
                .proposals
                .iter()
                .chain(&c.decided_proposals)
                .any(|(p, k)| *p == actor && k.target == e.key.target)
            {
                Some(Restriction::AlreadyProposed)
            } else {
                None
            };
            (e.key, restriction)
        })
}

pub fn proposals(s: &GameState, actor: PlayerId) -> impl Iterator<Item = EmergencyKey> + '_ {
    options(s, actor).filter_map(|(key, reason)| reason.is_none().then_some(key))
}

/// FindDiscussionOptions closes an invalid incident even while special
/// sessions are on cooldown. Do this on activation, keeping views read-only.
pub(crate) fn review(w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    if s.congress().emergencies.is_empty() || !major(s, actor) {
        return;
    }
    let invalid: Vec<_> = s
        .congress()
        .emergencies
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            (e.stage == Stage::Proposed
                && (actor == e.key.target || s.diplomacy().has_met(actor, e.key.target))
                && !hostile::valid(s, e))
            .then_some(i)
        })
        .collect();
    if !invalid.is_empty() {
        w.reject_invalid_emergencies(&invalid);
    }
    // Only the strategic activation on a special-session turn issues
    // ConsiderCongress. New incidents and cooldown expiry are informational.
    let s = w.state();
    let turn = s.turn();
    if s.congress().scheduled == Some(crate::state::congress::Segment::Special)
        && proposals(s, actor).next().is_some()
    {
        w.mark_emergency_review(actor, turn);
    }
}

pub(crate) fn submit(w: &mut WorldMut<'_>, actor: PlayerId, key: EmergencyKey) {
    w.change_diplomatic_favor(actor, -30);
    w.submit_emergency_discussion(actor, key);
}

pub(super) fn open(w: &mut WorldMut<'_>) -> bool {
    if w.state().congress().proposals.is_empty() {
        return false;
    }
    let turn = w.state().turn();
    // Stage two retains the first sender for each target/discussion pair.
    if w.state().congress().proposals.len() > 1 {
        w.prune_duplicate_emergency_proposals();
    }
    for index in 0..w.state().congress().proposals.len() {
        let s = w.state();
        let (_, key) = s.congress().proposals[index];
        if !major(s, key.target)
            || s.congress().agenda.contains(&Issue::Emergency(key))
            || !s
                .congress()
                .emergency(key)
                .is_some_and(|e| e.stage == Stage::Proposed && hostile::valid(s, e))
        {
            continue;
        }
        let e = s.congress().emergency(key).unwrap();
        let entrants = invitees(s, key, e.objective);
        w.open_emergency_session(key, entrants, turn);
    }
    if w.state().congress().agenda.is_empty() {
        return false;
    }

    true
}

pub(super) fn decide(w: &mut WorldMut<'_>, key: EmergencyKey, ballots: &[(PlayerId, Vote)]) {
    let turn = w.state().turn();
    let Some(e) = w.state().congress().emergency(key) else {
        return;
    };
    // A target eliminated during voting closes its incident immediately.
    // GetDiscussionsToApplyThisTurn skips discussions with an ending turn.
    if e.stage != Stage::Proposed {
        return;
    }
    let issue = Issue::Emergency(key);
    let entrants = super::ballots::discussion(issue, ballots, &e.entrants);
    let passed = entrants.is_some();
    let duration = w.state().game_speed().half(key.kind.duration() as i32) as u32;
    w.resolve_emergency(key, turn, duration, entrants);
    w.record_congress_resolution(
        turn,
        crate::state::congress::Resolution {
            target: crate::state::congress::Target::Emergency(key),
            support: passed,
        },
        ballots,
    );
    super::ballots::refund_discussion(w, issue, ballots, passed);
}

pub(crate) fn destroyed(w: &mut WorldMut<'_>, player: PlayerId) {
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    w.remove_player_from_emergencies(player);
    if w.state()
        .players()
        .iter()
        .any(|(id, _)| w.state().diplomacy().get(player, id).shared_emergency)
    {
        hostile::access(w)
    }
}

pub(crate) fn settle(w: &mut WorldMut<'_>) {
    let congress = w.state().congress();
    let count = congress.emergencies.len();
    if count == 0 && congress.competitions.is_empty() {
        return;
    }
    let turn = w.state().turn();
    // Merge the two creation-ordered lists before scoring. Activation and
    // rewards can append new discussions that must wait until next round.
    let competitions: Vec<_> = congress
        .competitions
        .iter()
        .map(|c| (c.preceding_emergencies, c.kind))
        .collect();
    let mut competitions = competitions.into_iter().peekable();
    let mut expired = 0;
    for original in 0..=count {
        while let Some((_, kind)) = competitions.next_if(|&(prior, _)| prior == original) {
            super::competitions::settle(w, kind);
        }
        if original == count {
            break;
        }
        let index = original - expired;
        let s = w.state();
        let e = &s.congress().emergencies[index];
        if e.stage == Stage::Proposed {
            continue;
        }
        if turn >= e.end + e.key.kind.lockout() {
            w.remove_emergency(index);
            expired += 1;
            continue;
        }
        if !e.accepting_scores() {
            continue;
        }
        let key = e.key;
        if e.stage == Stage::Approved && turn == e.start + 1 {
            if !hostile::valid(s, e) || e.entrants.is_empty() {
                w.reject_emergency(index);
                continue;
            }
            let plot = e
                .objective
                .filter(|&plot| {
                    key.kind != Kind::Military
                        || s.city_at_plot(plot)
                            .is_some_and(|(_, city)| city.owner == key.target)
                })
                .or_else(|| {
                    if key.kind.armed() {
                        s.cities()
                            .get(s.players().get(key.target)?.capital)
                            .map(|c| c.plot)
                    } else {
                        None
                    }
                });
            w.activate_emergency(index, plot);
            if key.kind.armed() {
                hostile::activate(w, index);
                hostile::access(w);
            } else if key.kind == Kind::Religious {
                for member in w.state().congress().emergencies[index].entrants.clone() {
                    w.end_friendship(member.player, key.target);
                }
            }
            let members = w.state().congress().emergencies[index].entrants.clone();
            signal(w, Some(key), &members, true);

            continue;
        }
        let (success, forced) = hostile::goal(s, e);
        if !success && !forced && turn < e.end && !e.entrants.is_empty() {
            continue;
        }
        // Scored aid reaching its deadline is successful even when no
        // positive score earns an award. Losing the last donor is a failure.
        let success = success || (key.kind.aid() && !forced && turn >= e.end);
        w.complete_emergency(index, turn, success);
        let entrants = w.state().congress().emergencies[index].entrants.clone();
        if key.kind.aid() {
            for member in &entrants {
                if !w.state().congress().can_send_aid(member.player) {
                    crate::economy::congress::revoke_projects(w, member.player, None);
                }
            }
            if success {
                super::rewards::aid(w, &entrants)
            }
        } else {
            hostile::reward(w, key, entrants.clone(), success);
        }
        signal(w, Some(key), &entrants, false);
    }
}

/// OnGameTurnStarted runs after Congress and the economic update. A goal
/// reached now is resolved when emergencies settle next round.
pub(crate) fn score_round(w: &mut WorldMut<'_>) {
    let s = w.state();
    let turn = s.turn();
    let mut updates = Vec::new();
    let mut religious = Vec::new();
    for (i, e) in s.congress().emergencies.iter().enumerate() {
        if e.stage != Stage::Active {
            continue;
        }
        if e.key.kind == Kind::Religious
            && turn > e.start + 1
            && let Some((_, city)) = e.objective.and_then(|plot| s.city_at_plot(plot))
        {
            let converted =
                city.majority_religion() != s.players().get(e.key.target).unwrap().religion;
            if converted
                || hostile::religious_goals(s).saturating_sub(e.progress.into())
                    > e.end.saturating_sub(turn)
            {
                religious.push((i, converted))
            }
        }
        for (j, p) in e.entrants.iter().enumerate() {
            let mut score = hostile::score(s, e, p.player);
            if s.is_at_war(p.player, e.key.target) {
                score -= match e.key.kind {
                    Kind::MilitaryAid => 200,
                    Kind::DisasterAid => 30,
                    _ => 0,
                };
            }
            if e.key.kind == Kind::DisasterAid {
                let c = s.climate();
                let excess =
                    c.account(p.player).map_or(0, |a| a.current - a.previous) - c.average_change;
                if excess > 0 {
                    score += (-400.0_f32 * 0.001 * excess as f32) as i32;
                }
            }
            if score != 0 {
                updates.push((i, j, score));
            }
        }
    }
    if !updates.is_empty() || !religious.is_empty() {
        w.apply_emergency_progress(&religious, &updates);
    }
    super::competitions::score_round(w);
}

/// PlayerInJointEmergency evaluates the incident that emitted the
/// start/end signal, including its members on the settlement round.
/// A later unrelated signal can release the opinion for recovery.
/// Shared sight and borders have their own, strictly armed lifetime.
pub(super) fn signal(
    w: &mut WorldMut<'_>,
    key: Option<EmergencyKey>,
    members: &[Entrant],
    start: bool,
) {
    let mut roster = c6_core::BitMask64::EMPTY;
    for m in members {
        roster.insert(m.player.index());
        if start {
            w.increment_emergencies_joined(m.player);
        }
    }
    let hostile = key.is_some_and(|k| !k.kind.aid());
    let eligible = |s: &GameState, id| major(s, id) && key.is_none_or(|k| k.target != id);
    for i in 0..w.state().players().slot_count() {
        let a = PlayerId::from_index(i);
        if !eligible(w.state(), a) {
            continue;
        }
        for j in 0..i {
            let b = PlayerId::from_index(j);
            if eligible(w.state(), b) {
                w.set_joint_emergency_opinion(
                    a,
                    b,
                    hostile && roster.contains(i) && roster.contains(j),
                );
            }
        }
    }
}

fn credit(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    target: Option<PlayerId>,
    lump: i32,
    per_turn: i32,
) {
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    let turn = w.state().turn();
    w.award_aid_emergency_scores(actor, target, lump, per_turn, turn);
}

pub(crate) fn project(w: &mut WorldMut<'_>, actor: PlayerId, points: i32) {
    // Project completion modifiers create gold for each beneficiary. They
    // include the last completed round even though scoring has closed.
    for i in 0..w.state().congress().emergencies.len() {
        let e = &w.state().congress().emergencies[i];
        if e.key.kind.aid()
            && e.stage.current(e.start, e.end, w.state().turn())
            && e.score(actor).is_some()
        {
            let target = e.key.target;
            w.change_gold(target, i64::from(points) * 100);
        }
    }
    credit(w, actor, None, points, 0);
}

pub(crate) fn gift(w: &mut WorldMut<'_>, d: &crate::state::diplomacy::Deal) {
    let t = &d.terms;
    if t.alliance.is_none()
        && !t.friendship
        && t.peace.is_none()
        && t.joint_war.is_none()
        && t.request == Default::default()
        && (t.give.gold != 0 || t.give.gold_per_turn != 0)
    {
        credit(
            w,
            d.from,
            Some(d.to),
            t.give.gold as i32,
            i32::from(t.give.gold_per_turn),
        );
    }
}

pub(crate) fn renege(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId, amount: u16) {
    credit(w, a, Some(b), 0, -i32::from(amount));
}
