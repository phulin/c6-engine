//! Targeted discussions interrupt the regular Congress schedule. Qualification
//! records the contacts at the incident, then rechecks invitees at the session.
use super::major;
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::Era;
use c6_state::{
    GameState, WorldMut,
    congress::{Emergency, EmergencyKey, EmergencyKind as Kind, Entrant, Issue, Stage, Vote},
};

fn invitees(s: &GameState, key: EmergencyKey) -> Vec<Entrant> {
    s.players()
        .iter()
        .filter_map(|(id, _)| {
            (id != key.target && major(s, id) && s.diplomacy().has_met(id, key.target)).then_some(
                Entrant {
                    player: id,
                    score: 0,
                },
            )
        })
        .collect()
}

fn qualify(w: &mut WorldMut<'_>, key: EmergencyKey) {
    let s = w.state();
    if !major(s, key.target) || s.congress().emergency(key).is_some() {
        return;
    }
    let entrants = invitees(s, key);
    if entrants.len() < 2 {
        return;
    }
    let start = s.turn();
    w.edit_congress(|c| {
        c.emergencies.push(Emergency {
            key,
            entrants,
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
        );
    }
}

pub(crate) fn war(w: &mut WorldMut<'_>, aggressor: PlayerId, target: PlayerId) {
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
        );
    }
}

pub fn proposals(s: &GameState, actor: PlayerId) -> impl Iterator<Item = EmergencyKey> + '_ {
    let c = s.congress();
    let open = major(s, actor)
        && s.world_era() >= Era::Medieval
        && c.agenda.is_empty()
        && c.last_special_session.map_or(s.turn() >= 15, |last| {
            last == s.turn() || s.turn() > last + 15
        });
    c.emergencies
        .iter()
        .filter(move |e| {
            open && e.stage == Stage::Proposed
                && e.key.target == actor
                && !c
                    .proposals
                    .iter()
                    .any(|(p, k)| *p == actor && k.target == e.key.target)
        })
        .map(|e| e.key)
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
    for index in 0..w.state().congress().proposals.len() {
        let s = w.state();
        let (_, key) = s.congress().proposals[index];
        if !major(s, key.target)
            || s.congress().agenda.contains(&Issue::Emergency(key))
            || !s
                .congress()
                .emergency(key)
                .is_some_and(|e| e.stage == Stage::Proposed)
        {
            continue;
        }
        let entrants = invitees(s, key);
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
    w.edit_congress(|c| {
        let e = c.emergencies.iter_mut().find(|e| e.key == key).unwrap();
        if let Some(entrants) = entrants {
            e.stage = Stage::Approved;
            e.start = turn;
            e.end = turn + 31;
            e.entrants = entrants;
        } else {
            e.stage = Stage::Rejected;
            e.end = e.start;
        }
    });
    super::ballots::refund_discussion(w, issue, ballots, passed);
    events.push(GameEvent::EmergencyVote { key, passed });
}

pub(crate) fn destroyed(w: &mut WorldMut<'_>, player: PlayerId) {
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
}

pub(crate) fn settle(w: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    if w.state().congress().emergencies.is_empty() {
        return;
    }
    let turn = w.state().turn();
    let mut changed = false;
    let mut finished = Vec::new();
    for event in &w.state().congress().emergencies {
        if event.stage == Stage::Proposed {
            continue;
        }
        if turn >= event.end + 30 {
            changed = true;
            continue;
        }
        changed |= event.stage == Stage::Approved && turn == event.start + 1;
        if event.accepting_scores()
            && (turn >= event.end
                || !major(w.state(), event.key.target)
                || event.entrants.is_empty())
        {
            finished.push(event.key);
        }
    }
    if changed || !finished.is_empty() {
        w.edit_congress(|c| {
            c.emergencies
                .retain(|e| e.stage == Stage::Proposed || turn < e.end + 30);
            for e in &mut c.emergencies {
                if finished.contains(&e.key) {
                    e.stage = Stage::Completed;
                    e.end = turn.saturating_sub(1);
                    events.push(GameEvent::EmergencyCompleted(e.key));
                } else if e.stage == Stage::Approved && turn == e.start + 1 {
                    e.stage = Stage::Active;
                    events.push(GameEvent::EmergencyStarted(e.key));
                }
            }
        });
    }
    for key in finished {
        let entrants = w
            .state()
            .congress()
            .emergency(key)
            .unwrap()
            .entrants
            .clone();
        super::rewards::aid(w, &entrants);
    }
    let s = w.state();
    let mut updates = Vec::new();
    for (i, e) in s.congress().emergencies.iter().enumerate() {
        if e.stage != Stage::Active {
            continue;
        }
        for (j, p) in e.entrants.iter().enumerate() {
            let mut score = 0;
            if s.is_at_war(p.player, e.key.target) {
                score -= match e.key.kind {
                    Kind::MilitaryAid => 200,
                    Kind::DisasterAid => 30,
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
    if !updates.is_empty() {
        w.edit_congress(|c| {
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
            if e.accepting_scores()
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
        if (e.accepting_scores()
            || (e.stage == Stage::Completed && e.end != e.start && e.end + 1 == w.state().turn()))
            && e.score(actor).is_some()
        {
            let target = e.key.target;
            let mut p = w.player_mut(target).unwrap();
            p.set_gold(p.gold.saturating_add(i64::from(points) * 100));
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
