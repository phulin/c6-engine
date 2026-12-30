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
use c6_rules::CompiledRules;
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
    w.edit_congress(|congress| {
        congress.emergencies.push(Emergency {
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
        })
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
        {
            w.edit_congress(|c| {
                for i in invalid {
                    let event = &mut c.emergencies[i];
                    event.stage = Stage::Rejected;
                    event.end = event.start;
                    c.proposals.retain(|&proposal| {
                        if proposal.1 == event.key {
                            c.decided_proposals.push(proposal);
                            return false;
                        }
                        true
                    });
                }
            });
        };
    }
    // Only the strategic activation on a special-session turn issues
    // ConsiderCongress. New incidents and cooldown expiry are informational.
    let s = w.state();
    let turn = s.turn();
    if s.congress().last_special_session == Some(turn) && proposals(s, actor).next().is_some() {
        w.edit_congress(|congress| congress.delegate_mut(actor).review_notice = Some(turn));
    }
}

pub(crate) fn submit(w: &mut WorldMut<'_>, actor: PlayerId, key: EmergencyKey) {
    w.edit_player(actor, |player| player.change_diplomatic_favor(-30));
    w.edit_congress(|congress| congress.proposals.push((actor, key)));
}

pub(super) fn open(w: &mut WorldMut<'_>) -> bool {
    if w.state().congress().proposals.is_empty() {
        return false;
    }
    let turn = w.state().turn();
    // Stage two retains the first sender for each target/discussion pair.
    if w.state().congress().proposals.len() > 1 {
        {
            w.edit_congress(|c| {
                let mut seen = Vec::new();
                c.proposals.retain(|&(_, key)| {
                    if seen.contains(&key) {
                        return false;
                    }
                    seen.push(key);
                    true
                });
            });
        };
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
        {
            w.edit_congress(|c| {
                c.emergencies
                    .iter_mut()
                    .find(|e| e.key == key)
                    .unwrap()
                    .entrants = entrants;
                c.agenda.push(Issue::Emergency(key));
                c.last_special_session = Some(turn);
            });
        };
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
    {
        w.edit_congress(|c| {
            if let Some(i) = c.proposals.iter().position(|&(_, k)| k == key) {
                c.decided_proposals.push(c.proposals.remove(i));
            }
            let e = c.emergencies.iter_mut().find(|e| e.key == key).unwrap();
            if let Some(entrants) = entrants {
                e.stage = Stage::Approved;
                e.start = turn;
                e.end = turn + duration + 1;
                e.entrants = entrants;
            } else {
                e.stage = Stage::Rejected;
                e.end = e.start;
            }
        });
    };
    w.edit_congress(|edit_congress| {
        edit_congress.record_decision(
            turn,
            crate::state::congress::Resolution {
                target: crate::state::congress::Target::Emergency(key),
                support: passed,
            },
            ballots,
        )
    });
    super::ballots::refund_discussion(w, issue, ballots, passed);
}

pub(crate) fn destroyed(w: &mut WorldMut<'_>, player: PlayerId) {
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    {
        w.edit_congress(|c| {
            // A submitted discussion survives the sender's defeat. The
            // remaining electorate is rebuilt when Congress opens the vote.
            c.proposals.retain(|&(_, key)| key.target != player);
            for e in &mut c.emergencies {
                e.entrants.retain(|p| p.player != player);
                if e.stage == Stage::Proposed && e.key.target == player {
                    e.stage = Stage::Rejected;
                    e.end = e.start;
                }
            }
        })
    };
    if w.state()
        .players()
        .iter()
        .any(|(id, _)| w.state().diplomacy().get(player, id).shared_emergency)
    {
        hostile::access(w)
    }
}

pub(crate) fn settle(w: &mut WorldMut<'_>) {
    let rules = w.rules();
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    let turn = w.state().turn();
    // New wars and pressure bursts can append discussions. Process only
    // the original roster, releasing each lockout in dispatch order.
    let mut expired = 0;
    for original in 0..w.state().congress().emergencies.len() {
        let index = original - expired;
        let s = w.state();
        let e = &s.congress().emergencies[index];
        if e.stage == Stage::Proposed {
            continue;
        }
        if turn >= e.end + e.key.kind.lockout() {
            w.edit_congress(|congress| congress.emergencies.remove(index));
            expired += 1;
            continue;
        }
        if !e.accepting_scores() {
            continue;
        }
        let key = e.key;
        if e.stage == Stage::Approved && turn == e.start + 1 {
            if !hostile::valid(s, e) || e.entrants.is_empty() {
                {
                    w.edit_congress(|c| {
                        let e = &mut c.emergencies[index];
                        e.stage = Stage::Rejected;
                        e.end = e.start;
                    });
                };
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
            {
                w.edit_congress(|c| {
                    let e = &mut c.emergencies[index];
                    e.stage = Stage::Active;
                    e.objective = plot;
                    e.success = false;
                });
            };
            if key.kind.armed() {
                hostile::activate(w, index);
                hostile::access(w);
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
        {
            w.edit_congress(|c| {
                let e = &mut c.emergencies[index];
                e.stage = Stage::Completed;
                e.end = turn.saturating_sub(1);

                e.success = success;
            });
        };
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
    let s = w.state();
    let mut updates = Vec::new();
    let mut religious = Vec::new();
    for (i, e) in s.congress().emergencies.iter().enumerate() {
        if e.stage != Stage::Active {
            continue;
        }
        // OnGameTurnStarted follows DoBeginTurn. A new goal or forced
        // loss is consumed at the next emergency settlement.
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
            let mut score = hostile::score(rules, s, e, p.player);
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
        {
            w.edit_congress(|c| {
                for (i, converted) in religious {
                    let e = &mut c.emergencies[i];
                    if converted {
                        e.progress += 1;
                    } else {
                        e.forced_failure = true;
                    }
                }
                for (i, j, n) in updates {
                    let p = &mut c.emergencies[i].entrants[j];
                    p.score = p.score.saturating_add(n);
                }
            })
        };
    }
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
            w.edit_player(m.player, |player| {
                player.emergencies_joined = player.emergencies_joined + 1;
            });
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
    {
        w.edit_congress(|c| {
            for e in &mut c.emergencies {
                if e.key.kind.aid()
                    && e.accepting_scores()
                    && target.is_none_or(|id| e.key.target == id)
                    && let Some(p) = e.entrants.iter_mut().find(|p| p.player == actor)
                {
                    let duration = e
                        .end
                        .saturating_sub(turn)
                        .min(crate::diplomacy::deals::DURATION);
                    p.score = p
                        .score
                        .saturating_add(lump)
                        .saturating_add(per_turn * duration as i32);
                }
            }
        })
    };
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
            w.edit_player(target, |p| {
                p.gold = p.gold.saturating_add(i64::from(points) * 100);
            });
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
