//! Targetless discussions share the regular vote segment. An approved
//! discussion scores events immediately and grants its projects next round.
use crate::WorldMut;
use crate::state::{
    GameState,
    congress::{Competition, Entrant, Issue, Stage, Vote},
};
use c6_core::PlayerId;
use c6_rules::{CompetitionKind as Kind, CompiledRules, DistrictRole, RegionalGroup};

pub(super) fn propose(w: &mut WorldMut<'_>) -> Option<Issue> {
    let s = w.state();
    let turn = s.turn();
    let nobel = s.players().iter().any(|(id, p)| {
        super::major(s, id)
            && w.rules()
                .leader(p.leader)
                .is_some_and(|d| d.enables_nobel_prizes())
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
    // StartEmergency checks the roster when creating an incident.
    // FindDiscussionInjections can still draw a pending incident after
    // an elimination leaves a single voter.
    // OnWorldCongressNormalStageThisPhase creates incidents in alliance
    // definition order. The draw below instead follows discussion order.
    for kind in Kind::INCIDENT_ORDER {
        if entrants.len() > 1
            && kind.eligible(w.state().world_era(), nobel)
            && w.state().congress().competition(kind).is_none()
        {
            w.edit_congress(|congress| {
                congress.competitions.push(Competition {
                    kind,
                    stage: Stage::Proposed,
                    start: turn,
                    end: 0,
                    entrants: entrants.clone(),
                })
            });
        }
    }
    let choices: Vec<_> = Kind::ALL
        .into_iter()
        .filter(|&kind| {
            w.state()
                .congress()
                .competition(kind)
                .is_some_and(|c| c.stage == Stage::Proposed)
        })
        .collect();
    if choices.is_empty() {
        return None;
    }
    let i = w.gameplay_rng().draw_index(choices.len());
    Some(Issue::Competition(choices[i]))
}

pub(super) fn decide(w: &mut WorldMut<'_>, kind: Kind, ballots: &[(PlayerId, Vote)]) {
    let Some(c) = w.state().congress().competition(kind) else {
        return;
    };
    let turn = w.state().turn();
    let issue = Issue::Competition(kind);
    let entrants = super::ballots::discussion(issue, ballots, &c.entrants);
    let passed = entrants.is_some();
    let duration = w.state().game_speed().half(29) as u32 + 1;
    {
        w.edit_congress(|c| {
            let event = c.competitions.iter_mut().find(|e| e.kind == kind).unwrap();
            if let Some(entrants) = entrants {
                event.stage = Stage::Approved;
                event.start = turn;
                event.end = turn + duration;
                event.entrants = entrants;
            } else {
                event.stage = Stage::Rejected;
                event.end = event.start;
            }
        });
    };
    w.edit_congress(|edit_congress| {
        edit_congress.record_decision(
            turn,
            crate::state::congress::Resolution {
                target: crate::state::congress::Target::Competition(kind),
                support: passed,
            },
            ballots,
        )
    });
    super::ballots::refund_discussion(w, issue, ballots, passed);
}

pub(crate) fn destroyed(w: &mut WorldMut<'_>, player: PlayerId) {
    if !w.state().congress().competitions.is_empty() {
        {
            w.edit_congress(|c| {
                for event in &mut c.competitions {
                    event.entrants.retain(|e| e.player != player);
                }
            })
        };
    }
}

pub(crate) fn settle(w: &mut WorldMut<'_>) {
    let r = w.rules();
    if w.state().congress().competitions.is_empty() {
        return;
    }
    let turn = w.state().turn();
    // DoTurn snapshots existing incidents in creation order. A pending
    // incident from a prior Congress can precede a newly eligible one.
    let kinds: Vec<_> = w
        .state()
        .congress()
        .competitions
        .iter()
        .map(|c| c.kind)
        .collect();
    for kind in kinds {
        let c = w.state().congress().competition(kind).unwrap();
        if c.stage == Stage::Proposed {
            continue;
        }
        if turn >= c.end + 60 {
            w.edit_congress(|congress| congress.competitions.retain(|e| e.kind != kind));
            continue;
        }
        if !c.accepting_scores() {
            continue;
        }
        if c.stage == Stage::Approved && turn == c.start + 1 && c.entrants.is_empty() {
            // DoTurn averts a vote with no surviving members before
            // activation. Only an already active event can finish early.
            {
                w.edit_congress(|session| {
                    let event = session
                        .competitions
                        .iter_mut()
                        .find(|e| e.kind == kind)
                        .unwrap();
                    event.stage = Stage::Rejected;
                    event.end = event.start;
                });
            };
        } else if turn == c.end || c.entrants.is_empty() {
            let mut completed = c.clone();
            completed
                .entrants
                .retain(|e| super::major(w.state(), e.player));
            completed.stage = Stage::Completed;
            completed.end = turn.saturating_sub(1);
            {
                w.edit_congress(|c| {
                    *c.competitions.iter_mut().find(|e| e.kind == kind).unwrap() = completed.clone()
                })
            };
            for member in &completed.entrants {
                crate::economy::congress::revoke_projects(w, member.player, Some(kind));
            }
            super::rewards::grant(w, &completed);
            super::emergency::signal(w, None, &completed.entrants, false);
        } else if c.stage == Stage::Approved && turn == c.start + 1 {
            w.edit_congress(|congress| {
                congress
                    .competitions
                    .iter_mut()
                    .find(|e| e.kind == kind)
                    .unwrap()
                    .stage = Stage::Active
            });
            let members = w
                .state()
                .congress()
                .competition(kind)
                .unwrap()
                .entrants
                .clone();
            super::emergency::signal(w, None, &members, true);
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
        Kind::ClimateAccords => s.climate().accords_points(actor),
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
