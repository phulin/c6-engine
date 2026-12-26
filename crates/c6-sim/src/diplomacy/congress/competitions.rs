//! Targetless discussions share the regular vote segment. An approved
//! discussion scores events immediately and grants its projects next round.
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::{CompetitionKind as Kind, CompiledRules, DistrictRole, RegionalGroup};
use c6_state::{
    GameState, WorldMut,
    congress::{Competition, Entrant, Issue, Stage, Vote},
};

pub(super) fn propose(r: &CompiledRules, w: &mut WorldMut<'_>) -> Option<Issue> {
    let s = w.state();
    let turn = s.turn();
    let nobel = s.players().iter().any(|(id, p)| {
        super::major(s, id) && r.leader(p.leader).is_some_and(|d| d.enables_nobel_prizes())
    });
    let entrants: Vec<_> = s
        .players()
        .iter()
        .filter_map(|(id, _)| {
            super::major(s, id).then_some(Entrant {
                player: id,
                score: 0,
            })
        })
        .collect();
    if entrants.len() < 2 {
        return None;
    }
    let mut choices = Vec::new();
    for kind in Kind::ALL {
        if let Some(c) = w.state().congress().competition(kind) {
            if c.stage == Stage::Proposed {
                choices.push(kind);
            }
        } else if kind.eligible(w.state().world_era(), nobel) {
            w.edit_congress(|c| {
                c.competitions.push(Competition {
                    kind,
                    stage: Stage::Proposed,
                    start: turn,
                    end: 0,
                    entrants: entrants.clone(),
                })
            });
            choices.push(kind);
        }
    }
    if choices.is_empty() {
        return None;
    }
    let i = w.gameplay_rng().draw_index(choices.len());
    Some(Issue::Competition(choices[i]))
}

pub(super) fn decide(
    w: &mut WorldMut<'_>,
    kind: Kind,
    ballots: &[(PlayerId, Vote)],
    events: &mut Vec<GameEvent>,
) {
    let Some(c) = w.state().congress().competition(kind) else {
        return;
    };
    let turn = w.state().turn();
    let mut votes = 0;
    let mut participants = Vec::new();
    for e in &c.entrants {
        if !super::major(w.state(), e.player) {
            continue;
        }
        let v = ballots
            .iter()
            .find(|(id, v)| *id == e.player && v.choice.target.issue() == Issue::Competition(kind));
        let count = v.map_or(-1, |(_, v)| {
            if v.choice.support {
                i32::from(v.votes)
            } else {
                -i32::from(v.votes)
            }
        });
        votes += count;
        if count > 0 {
            participants.push(*e);
        }
    }
    let passed = votes > 0 && !participants.is_empty();
    w.edit_congress(|c| {
        let event = c.competitions.iter_mut().find(|e| e.kind == kind).unwrap();
        if passed {
            event.stage = Stage::Approved;
            event.start = turn;
            event.end = turn + super::INTERVAL;
            event.entrants = participants;
        } else {
            event.stage = Stage::Rejected;
            event.end = event.start;
        }
    });
    for &(actor, v) in ballots {
        if v.choice.target.issue() == Issue::Competition(kind)
            && v.choice.support != passed
            && v.cost() != 0
        {
            let mut p = w.player_mut(actor).unwrap();
            p.set_diplomatic_favor(p.diplomatic_favor.saturating_add(v.cost()));
        }
    }
    events.push(GameEvent::CompetitionVote { kind, passed });
}

pub(crate) fn destroyed(w: &mut WorldMut<'_>, player: PlayerId) {
    if !w.state().congress().competitions.is_empty() {
        w.edit_congress(|c| {
            for event in &mut c.competitions {
                if event.accepting_scores() || event.stage == Stage::Proposed {
                    event.entrants.retain(|e| e.player != player);
                }
            }
        });
    }
}

pub(crate) fn settle(r: &CompiledRules, w: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    if w.state().congress().competitions.is_empty() {
        return;
    }
    let turn = w.state().turn();
    for kind in Kind::ALL {
        let Some(c) = w.state().congress().competition(kind) else {
            continue;
        };
        if c.stage == Stage::Proposed {
            continue;
        }
        if turn >= c.end + 60 {
            w.edit_congress(|c| c.competitions.retain(|e| e.kind != kind));
            continue;
        }
        if !c.accepting_scores() {
            continue;
        }
        if turn == c.end || c.entrants.is_empty() {
            let mut completed = c.clone();
            completed
                .entrants
                .retain(|e| super::major(w.state(), e.player));
            completed.stage = Stage::Completed;
            completed.end = turn.saturating_sub(1);
            w.edit_congress(|c| {
                *c.competitions.iter_mut().find(|e| e.kind == kind).unwrap() = completed.clone()
            });
            super::rewards::grant(r, w, &completed);
            events.push(GameEvent::CompetitionCompleted(kind));
        } else if c.stage == Stage::Approved && turn == c.start + 1 {
            w.edit_congress(|c| {
                c.competitions
                    .iter_mut()
                    .find(|e| e.kind == kind)
                    .unwrap()
                    .stage = Stage::Active
            });
            events.push(GameEvent::CompetitionStarted(kind));
        }
    }
    let mut updates = Vec::new();
    for event in &w.state().congress().competitions {
        if event.stage != Stage::Active {
            continue;
        }
        for e in &event.entrants {
            let n = income(r, w.state(), event.kind, e.player);
            if n > 0 {
                updates.push((e.player, event.kind, n));
            }
        }
    }
    for (id, kind, n) in updates {
        w.score_competition(id, kind, n);
    }
}

fn income(r: &CompiledRules, s: &GameState, kind: Kind, actor: PlayerId) -> i32 {
    let Some(p) = s.players().get(actor).filter(|p| p.alive) else {
        return 0;
    };
    match kind {
        Kind::NobelPeace => p.new_favor.max(0),
        Kind::ClimateAccords => {
            let c = s.climate();
            let delta = c.account(actor).map_or(0, |a| a.current - a.previous);
            (c.worst_change - delta).max(0)
        }
        Kind::SpaceStation => {
            // Replacements count only in the absence of the base district.
            let mut campus = [0; 2];
            let mut ports = 0;
            for d in p
                .cities
                .iter()
                .filter_map(|&id| s.cities().get(id))
                .flat_map(|c| &c.districts)
                .filter_map(|&id| s.districts().get(id))
                .filter(|d| d.completed)
            {
                let def = r.district(d.kind);
                match def.role {
                    DistrictRole::Spaceport => ports += 1,
                    DistrictRole::Campus => campus[def.unique as usize] += 1,
                    _ => {}
                }
            }
            ports * 5 + if campus[0] == 0 { campus[1] } else { campus[0] }
        }
        Kind::WorldGames => p
            .cities
            .iter()
            .filter_map(|&id| s.cities().get(id))
            .flat_map(|c| c.buildings.iter_ones())
            .filter(|&i| {
                r.buildings[i].regional.as_ref().is_some_and(|b| {
                    matches!(
                        b.group,
                        RegionalGroup::Stadium | RegionalGroup::AquaticsCenter
                    )
                })
            })
            .count() as i32,
        _ => 0,
    }
}
