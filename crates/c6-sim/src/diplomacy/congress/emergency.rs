//! Targeted discussions interrupt the regular Congress schedule. Qualification
//! records the contacts at the incident, then rechecks invitees at the session.
pub(crate) mod hostile;
use super::major;
use crate::GameEvent;
use c6_core::PlayerId;
use c6_core::PlotId;
use c6_rules::CompiledRules;
use c6_rules::Era;
use c6_state::diplomacy::WarCause;
use c6_state::{
    GameState, WorldMut,
    congress::{Emergency, EmergencyKey, EmergencyKind as Kind, Entrant, Issue, Stage, Vote},
};

fn invitees(
    s: &GameState,
    key: EmergencyKey,
    objective: Option<PlotId>,
    victim: Option<PlayerId>,
) -> Vec<Entrant> {
    s.players()
        .iter()
        .filter_map(|(id, _)| {
            (id != key.target
                && major(s, id)
                && s.diplomacy().has_met(id, key.target)
                && hostile::invited(s, key, id, objective, victim))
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
    let entrants = invitees(s, key, objective, victim);
    // XP2 StartEmergency requires more than one member. HasMet(self)
    // is false even for aid, so the target's vote never qualifies a Duel.
    if entrants.len() < 2 {
        return;
    }
    let start = s.turn();
    w.edit_congress(|c| {
        c.emergencies.push(Emergency {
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
    ) && w.state().diplomacy().get(aggressor, target).alliance_points >= 320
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

pub fn proposals(s: &GameState, actor: PlayerId) -> impl Iterator<Item = EmergencyKey> + '_ {
    let c = s.congress();
    let interval = s.game_speed().half(15) as u32;
    let open = major(s, actor)
        && s.world_era() >= Era::Medieval
        && c.agenda.is_empty()
        && c.last_special_session.map_or(s.turn() >= interval, |last| {
            last == s.turn() || s.turn() > last + interval
        });
    c.emergencies
        .iter()
        .filter(move |e| {
            open && e.stage == Stage::Proposed
                && hostile::valid(s, e)
                && if e.key.kind.aid() {
                    e.key.target == actor
                } else {
                    e.score(actor).is_some()
                }
                && !c
                    .proposals
                    .iter()
                    .any(|(p, k)| *p == actor && k.target == e.key.target)
        })
        .map(|e| e.key)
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
        w.edit_congress(|c| {
            for i in invalid {
                let event = &mut c.emergencies[i];
                event.stage = Stage::Rejected;
                event.end = event.start;
            }
        });
    }
}

pub(crate) fn submit(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    key: EmergencyKey,
    events: &mut Vec<GameEvent>,
) {
    {
        let mut p = w.player_mut(actor).unwrap();
        p.set_diplomatic_favor((p.diplomatic_favor - 30).max(0));
    }
    w.edit_congress(|c| c.proposals.push((actor, key)));
    events.push(GameEvent::EmergencyProposed {
        proposer: actor,
        key,
    });
}

pub(super) fn open(w: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) -> bool {
    if w.state().congress().proposals.is_empty() {
        return false;
    }
    let turn = w.state().turn();
    // Stage two retains the first sender for each target/discussion pair.
    if w.state().congress().proposals.len() > 1 {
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
        let entrants = invitees(s, key, e.objective, e.victim);
        w.edit_congress(|c| {
            c.emergencies
                .iter_mut()
                .find(|e| e.key == key)
                .unwrap()
                .entrants = entrants;
            c.agenda.push(Issue::Emergency(key));
            c.last_special_session = Some(turn);
        });
    }
    if w.state().congress().agenda.is_empty() {
        return false;
    }
    events.push(GameEvent::CongressOpened);
    true
}

pub(super) fn decide(
    w: &mut WorldMut<'_>,
    key: EmergencyKey,
    ballots: &[(PlayerId, Vote)],
    events: &mut Vec<GameEvent>,
) {
    let turn = w.state().turn();
    let Some(e) = w.state().congress().emergency(key) else {
        return;
    };
    let issue = Issue::Emergency(key);
    let entrants = super::ballots::discussion(issue, ballots, &e.entrants);
    let passed = entrants.is_some();
    let duration = w.state().game_speed().half(key.kind.duration() as i32) as u32;
    w.edit_congress(|c| {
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
    super::ballots::refund_discussion(w, issue, ballots, passed);
    events.push(GameEvent::EmergencyVote { key, passed });
}

pub(crate) fn destroyed(rules: &CompiledRules, w: &mut WorldMut<'_>, player: PlayerId) {
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    w.edit_congress(|c| {
        c.proposals
            .retain(|&(id, key)| id != player && key.target != player);
        for e in &mut c.emergencies {
            if e.accepting_scores() || e.stage == Stage::Proposed {
                e.entrants.retain(|p| p.player != player);
                if e.key.target == player && e.stage == Stage::Proposed {
                    e.stage = Stage::Rejected;
                    e.end = e.start;
                }
            }
        }
    });
    if w.state()
        .players()
        .iter()
        .any(|(id, _)| w.state().diplomacy().get(player, id).shared_emergency)
    {
        hostile::access(rules, w)
    }
}

pub(crate) fn settle(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    w: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    let turn = w.state().turn();
    let mut expired = false;
    let mut access = false;
    // Activation can declare wars and append discussions. Only process
    // emergencies present when the turn began.
    for index in 0..w.state().congress().emergencies.len() {
        let s = w.state();
        let e = &s.congress().emergencies[index];
        if e.stage == Stage::Proposed {
            continue;
        }
        if turn >= e.end + e.key.kind.lockout() {
            expired = true;
            continue;
        }
        if !e.accepting_scores() {
            continue;
        }
        let key = e.key;
        if e.stage == Stage::Approved && turn == e.start + 1 {
            if !hostile::valid(s, e) || e.entrants.is_empty() {
                w.edit_congress(|c| {
                    let e = &mut c.emergencies[index];
                    e.stage = Stage::Rejected;
                    e.end = e.start;
                });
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
            w.edit_congress(|c| {
                let e = &mut c.emergencies[index];
                e.stage = Stage::Active;
                e.objective = plot;
                e.success = false;
            });
            events.push(GameEvent::EmergencyStarted(key));
            if key.kind.armed() {
                access = true;
                hostile::activate(rules, ids, w, index, events);
            }
            continue;
        }
        let (success, forced) = hostile::goal(s, e);
        if !success && !forced && turn < e.end && !e.entrants.is_empty() {
            continue;
        }
        // Scored aid reaching its deadline is successful even when no
        // positive score earns an award. Losing the last donor is a failure.
        let success = success || (key.kind.aid() && !forced && turn >= e.end);
        w.edit_congress(|c| {
            let e = &mut c.emergencies[index];
            e.stage = Stage::Completed;
            e.end = turn.saturating_sub(1);

            e.success = success;
        });
        events.push(GameEvent::EmergencyCompleted(key));
        let entrants = w.state().congress().emergencies[index].entrants.clone();
        if key.kind.aid() {
            for member in &entrants {
                if !w.state().congress().can_send_aid(member.player) {
                    crate::economy::congress::revoke_projects(rules, w, member.player, None);
                }
            }
            if success {
                super::rewards::aid(w, &entrants)
            }
        } else {
            access |= key.kind.armed();
            hostile::reward(rules, w, key, entrants, success);
        }
    }
    if expired {
        w.edit_congress(|c| {
            c.emergencies.retain(|e| {
                e.stage == Stage::Proposed
                    || e.accepting_scores()
                    || turn < e.end + e.key.kind.lockout()
            })
        })
    }
    if access {
        hostile::access(rules, w)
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
            if converted || 16u32.saturating_sub(e.progress.into()) > e.end.saturating_sub(turn) {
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
        });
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
    });
}

pub(crate) fn project(w: &mut WorldMut<'_>, actor: PlayerId, points: i32) {
    // Project completion modifiers create gold for each beneficiary. They
    // include the last completed round even though scoring has closed.
    for i in 0..w.state().congress().emergencies.len() {
        let e = &w.state().congress().emergencies[i];
        if e.key.kind.aid()
            && (e.accepting_scores()
                || (e.stage == Stage::Completed
                    && e.end != e.start
                    && e.end + 1 == w.state().turn()))
            && e.score(actor).is_some()
        {
            let target = e.key.target;
            let mut p = w.player_mut(target).unwrap();
            *p.gold_mut() = p.gold.saturating_add(i64::from(points) * 100);
        }
    }
    credit(w, actor, None, points, 0);
}

pub(crate) fn gift(w: &mut WorldMut<'_>, d: &c6_state::diplomacy::Deal) {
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

pub(crate) fn renege(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    let amount: i32 = w
        .state()
        .diplomacy()
        .deals()
        .iter()
        .filter(|d| d.active && d.between(a, b))
        .map(|d| {
            i32::from(if d.from == a {
                d.terms.give.gold_per_turn
            } else {
                d.terms.request.gold_per_turn
            })
        })
        .sum();
    if amount > 0 {
        credit(w, a, Some(b), 0, -amount);
    }
}
